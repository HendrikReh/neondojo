//! Rendered Anki cards share the ordinary deck and review tables. Card faces and
//! media are loaded separately from card lists and the learning queue.
use super::super::*;
use super::import::{check_package_path, copy_package_from_path, package_io_error};
use anyhow::{Context, Result, ensure};
use std::path::Path as FilePath;
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncReadExt};

/// Bound the file on disk, its expanded ZIP entries, and all decoded media.
pub(super) const MAX_PACKAGE_BYTES: u64 = 1 << 30;

/// The payload `kind` of a rendered Anki card.
pub(in crate::learning) const KIND: &str = "anki";

#[derive(Debug, Serialize, Deserialize)]
pub(in crate::learning) struct AnkiCard {
    pub kind: String,
    pub prompt: String,
}

#[derive(Deserialize)]
struct DeckImport {
    name: String,
    cards: usize,
}

#[derive(Deserialize)]
struct PackageImport {
    package: String,
    decks: Vec<DeckImport>,
}

#[derive(Deserialize)]
pub(super) struct ImportedCard {
    pub(super) guid: String,
    pub(super) template_number: i32,
    pub(super) deck: String,
    pub(super) prompt: String,
    pub(super) tags: Vec<String>,
    pub(super) css: String,
    pub(super) front: String,
    pub(super) back: String,
}

#[derive(Debug, Serialize)]
pub struct ImportedAnkiDeck {
    pub name: String,
    pub cards: usize,
}

/// How an incoming Anki note interacts with a previously imported GUID.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AnkiReimportPolicy {
    #[default]
    Update,
    KeepMine,
    MergeNoteTypes,
}

#[derive(Debug, Serialize)]
pub struct AnkiImportReport {
    pub decks: Vec<ImportedAnkiDeck>,
    pub counts: AnkiImportCounts,
}

#[derive(Debug, Default, Serialize)]
pub struct AnkiImportCounts {
    pub notes: usize,
    pub fields: usize,
    pub field_values: usize,
    pub note_types: usize,
    pub templates: usize,
    pub cards: usize,
    pub decks: usize,
    pub tags: usize,
    pub media: usize,
}

#[derive(Debug, Clone)]
pub struct AnkiMediaBlob {
    pub content_type: String,
    pub bytes: Vec<u8>,
}

pub struct AnkiPackagePreview {
    pub deck_names: Vec<String>,
    pub cards: usize,
    /// Number of incoming cards with a known note GUID and template ordinal.
    /// The selected note policy can still change individual merge decisions.
    pub matches: usize,
    pub media_files: usize,
    pub media_bytes: usize,
    package: PreparedImport,
}

struct PreparedImport {
    rendered: RenderedPackage,
    source: super::source_model::SourceModel,
    _permit: tokio::sync::OwnedSemaphorePermit,
}

async fn read_package_file(
    directory: crate::async_temp_dir::AsyncTempDir,
    package: std::path::PathBuf,
    permit: tokio::sync::OwnedSemaphorePermit,
    with_progress: bool,
) -> Result<PreparedImport, crate::domain_error::DomainError> {
    let inspected = package.clone();
    let (directory, inspection, _permit) =
        tokio::task::spawn_blocking(move || (directory, inspect_archive(&inspected), permit))
            .await
            .map_err(anyhow::Error::from)?;
    inspection.map_err(|error| {
        crate::domain_error::DomainError::invalid(format!("Invalid Anki package: {error}"))
    })?;
    let (_directory, _permit, result) = tokio::task::spawn_blocking(move || {
        (
            directory,
            _permit,
            super::native_package::read(&package, with_progress),
        )
    })
    .await
    .map_err(anyhow::Error::from)?;
    let (rendered, source) = result.map_err(|e| {
        crate::domain_error::DomainError::invalid(format!("Cannot import this Anki package: {e:#}"))
    })?;
    Ok(PreparedImport {
        rendered,
        source,
        _permit,
    })
}

async fn save_package(
    state: &AppState,
    package: PreparedImport,
    policy: AnkiReimportPolicy,
) -> Result<AnkiImportReport, crate::domain_error::DomainError> {
    let PreparedImport {
        rendered,
        source,
        _permit,
    } = package;
    super::sqlite::save_rendered_package_with_policy(
        state.library(),
        rendered,
        Some(source),
        policy,
    )
    .await
    .map_err(|error| {
        if error.is::<rusqlite::Error>() {
            crate::domain_error::DomainError::from(error)
        } else {
            crate::domain_error::DomainError::invalid(format!(
                "Cannot import this Anki package: {error}"
            ))
        }
    })
}

pub(crate) async fn import_anki_package_from_path(
    state: &AppState,
    path: &FilePath,
    with_progress: bool,
    policy: AnkiReimportPolicy,
) -> Result<AnkiImportReport, crate::domain_error::DomainError> {
    save_package(
        state,
        prepare_package(state, path, with_progress).await?,
        policy,
    )
    .await
}

pub(crate) async fn save_preview(
    state: &AppState,
    preview: AnkiPackagePreview,
    policy: AnkiReimportPolicy,
) -> Result<AnkiImportReport, crate::domain_error::DomainError> {
    save_package(state, preview.package, policy).await
}

pub(crate) async fn preview_package(
    state: &AppState,
    path: &FilePath,
    with_progress: bool,
) -> Result<AnkiPackagePreview, crate::domain_error::DomainError> {
    let package = prepare_package(state, path, with_progress).await?;
    Ok(state.library().read(move |db| -> anyhow::Result<_> {
        let rendered=&package.rendered;
        let mut known=db.prepare("SELECT EXISTS(SELECT 1 FROM anki_card_notes n JOIN anki_card_faces f ON f.card_id=n.card_id WHERE n.guid=?1 AND f.template_number=?2)")?;
        let mut matches=0;
        for card in &rendered.cards {
            if let PackageCard::Source(card)=card {
                matches+=known.query_row((&card.guid,card.number),|r|r.get::<_,usize>(0))?;
            }
        }
        Ok(AnkiPackagePreview {
            deck_names:rendered.decks.iter().map(|(name,_)|name.clone()).collect(),
            cards:rendered.cards.len(),matches,
            media_files:rendered.media.len(),
            media_bytes:rendered.media.iter().map(|(_,_,data)|data.len()).sum(),
            package,
        })
    }).await?)
}

async fn prepare_package(
    state: &AppState,
    path: &FilePath,
    with_progress: bool,
) -> Result<PreparedImport, crate::domain_error::DomainError> {
    check_package_path(path, MAX_PACKAGE_BYTES).await?;
    let permit = state
        .anki_limits
        .package_import
        .clone()
        .try_acquire_owned()
        .map_err(|_| {
            crate::domain_error::DomainError::too_many_requests(
                "An Anki package import is already running",
            )
        })?;
    let directory = crate::async_temp_dir::AsyncTempDir::new().await?;
    let package = directory.path().join("upload.apkg");
    let mut destination = tokio::fs::File::create(&package)
        .await
        .map_err(package_io_error)?;
    copy_package_from_path(path, &mut destination, MAX_PACKAGE_BYTES).await?;
    drop(destination);
    read_package_file(directory, package, permit, with_progress).await
}

pub(super) const MAX_UNCOMPRESSED: u64 = 512 * 1024 * 1024;

fn inspect_archive(path: &FilePath) -> Result<()> {
    inspect_archive_within(path, MAX_PACKAGE_BYTES)
}

/// Checks that the package holds an Anki collection and decompresses to at
/// most `limit` bytes. The sizes in ZIP headers are the uploader's claims, so
/// every entry is decompressed and counted; this also verifies its checksum.
fn inspect_archive_within(path: &FilePath, limit: u64) -> Result<()> {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(path)?)?;
    ensure!(archive.len() <= 20_000, "Too many package entries");
    let mut remaining = limit;
    let mut collection = false;
    for index in 0..archive.len() {
        let mut file = archive.by_index(index)?;
        collection |= matches!(
            file.name(),
            "collection.anki2" | "collection.anki21" | "collection.anki21b"
        );
        let read = std::io::copy(
            &mut std::io::Read::take(&mut file, remaining.saturating_add(1)),
            &mut std::io::sink(),
        )?;
        ensure!(
            read <= remaining,
            "Uncompressed package exceeds {} MiB",
            limit / (1024 * 1024)
        );
        remaining -= read;
    }
    ensure!(collection, "No Anki collection in the package");
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    Front,
    Back,
}

impl Side {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Front => "front",
            Self::Back => "back",
        }
    }

    pub fn parse(side: &str) -> Option<Self> {
        match side {
            "front" => Some(Self::Front),
            "back" => Some(Self::Back),
            _ => None,
        }
    }
}

/// Imported template fields for one card side. The transport supplies the document shell.
#[derive(Debug)]
pub struct AnkiCardFaceParts {
    pub xg2anki: bool,
    pub audio: Option<super::audio::FaceAudio>,
    pub package: String,
    pub css: String,
    pub content: String,
    pub template_number: i32,
}

pub fn is_valid_package_hash(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit())
}

pub(super) fn portable_source_hash(value: &str) -> Option<&str> {
    let (snapshot, source) = value.strip_prefix("ndeck-")?.split_once('-')?;
    (is_valid_package_hash(snapshot) && is_valid_package_hash(source)).then_some(source)
}

pub fn is_valid_media_namespace(value: &str) -> bool {
    is_valid_package_hash(value) || portable_source_hash(value).is_some()
}

impl AnkiCardFaceParts {
    pub fn style_text(&self) -> std::borrow::Cow<'_, str> {
        escape_css_for_style_tag(&self.css)
    }

    /// Reviewer content with its side-specific replay and autoplay controls.
    pub fn reviewer_body(&self) -> std::borrow::Cow<'_, str> {
        self.reviewer_body_with_play_label("Play")
    }

    pub fn reviewer_body_with_play_label(&self, play_label: &str) -> std::borrow::Cow<'_, str> {
        let Some(audio) = &self.audio else {
            return (&self.content).into();
        };
        #[derive(Serialize)]
        struct Playback<'a> {
            #[serde(flatten)]
            face: &'a super::audio::FaceAudio,
            play_label: &'a str,
        }
        // The HTML parser treats a closing script tag inside JSON as markup.
        let data = serde_json::to_string(&Playback {
            face: audio,
            play_label,
        })
        .expect("serializable playback list")
        .replace('<', "\\u003c");
        format!(
            r#"{}<script type="application/json">{data}</script><script>{}</script>"#,
            self.content,
            include_str!("review_audio.js")
        )
        .into()
    }

    pub(crate) fn http_document(&self) -> String {
        let base = if is_valid_media_namespace(&self.package) {
            format!(
                r#"<base href="/api/anki-media/{}/" target="_blank">"#,
                self.package
            )
        } else {
            String::new()
        };
        format!(
            r#"<!doctype html><html><head><meta charset="utf-8">{base}<style>{}</style></head><body class="card card{} mac">{}</body></html>"#,
            self.style_text(),
            self.template_number,
            self.reviewer_body(),
        )
    }
}

pub(crate) async fn load_card_face_parts(
    state: &AppState,
    card_id: Uuid,
    side: Side,
) -> Result<AnkiCardFaceParts, crate::domain_error::DomainError> {
    super::sqlite::card_face(state.library(), card_id, side)
        .await?
        .ok_or_else(crate::domain_error::DomainError::missing)
}

fn escape_css_for_style_tag(css: &str) -> std::borrow::Cow<'_, str> {
    const NEEDLE: &[u8] = b"</style";
    let bytes = css.as_bytes();
    let mut out: Option<String> = None;
    let mut last = 0;
    let mut i = 0;
    while i + NEEDLE.len() <= bytes.len() {
        if bytes[i..i + NEEDLE.len()].eq_ignore_ascii_case(NEEDLE) {
            let buf = out.get_or_insert_with(|| String::with_capacity(css.len() + 8));
            buf.push_str(&css[last..i]);
            buf.push_str("<\\/");
            buf.push_str(&css[i + 2..i + NEEDLE.len()]);
            i += NEEDLE.len();
            last = i;
        } else {
            i += 1;
        }
    }
    match out {
        Some(mut buf) => {
            buf.push_str(&css[last..]);
            std::borrow::Cow::Owned(buf)
        }
        None => std::borrow::Cow::Borrowed(css),
    }
}

pub(crate) async fn load_media_blob(
    state: &AppState,
    package: &str,
    name: &str,
) -> Result<AnkiMediaBlob, crate::domain_error::DomainError> {
    super::sqlite::media(state.library(), package.to_owned(), name.to_owned())
        .await?
        .ok_or_else(crate::domain_error::DomainError::missing)
}

/// Preserve opaque files as attachments when the reviewer has no decoder.
pub(super) fn attachment_type(name: &str, bytes: &[u8]) -> &'static str {
    super::audio::mime(bytes)
        .or_else(|| media_type(name, bytes).ok())
        .unwrap_or("application/octet-stream")
}

pub(super) fn media_type(name: &str, bytes: &[u8]) -> Result<&'static str> {
    let media_type = match bytes {
        [0xff, 0xd8, 0xff, ..] => "image/jpeg",
        [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, ..] => "image/png",
        [b'G', b'I', b'F', b'8', b'7' | b'9', b'a', ..] => "image/gif",
        [
            b'R',
            b'I',
            b'F',
            b'F',
            _,
            _,
            _,
            _,
            b'W',
            b'E',
            b'B',
            b'P',
            ..,
        ] => "image/webp",
        _ if name
            .rsplit_once('.')
            .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("svg"))
            && std::str::from_utf8(bytes).is_ok_and(|s| s.contains("<svg")) =>
        {
            "image/svg+xml"
        }
        _ => anyhow::bail!("Unsupported media in {name}"),
    };
    Ok(media_type)
}

/// A rendered card checked and ready to save.
pub(super) struct PreparedCard {
    pub(super) audio: Option<String>,
    pub(super) deck: String,
    pub(super) signature: String,
    pub(super) guid: String,
    pub(super) payload: serde_json::Value,
    pub(super) tags: Vec<String>,
    pub(super) css: String,
    pub(super) front: String,
    pub(super) back: String,
    pub(super) template_number: i32,
}

pub(super) fn study_tags(values: Vec<String>) -> Result<BTreeSet<String>> {
    let mut tags = BTreeSet::new();
    for tag in values {
        // A comma separates terms in the NeonDojo topic filter.
        let tag = tag.replace(',', " ");
        tags.extend(
            topics::tags(vec![tag]).map_err(|error| anyhow::anyhow!("{}", error.body.error))?,
        );
    }
    Ok(tags)
}

pub(super) fn prepare_card(input: ImportedCard) -> Result<PreparedCard> {
    ensure!(
        !input.guid.is_empty() && input.guid.len() <= 64,
        "Invalid Anki card GUID"
    );
    ensure!(input.template_number > 0, "Invalid Anki template number");
    ensure!(
        input.prompt.len() <= 500 && !input.front.is_empty() && !input.back.is_empty(),
        "Invalid Anki card content"
    );
    ensure!(
        input.css.len() <= 1024 * 1024
            && input.front.len() <= 2 * 1024 * 1024
            && input.back.len() <= 2 * 1024 * 1024,
        "Anki card is too large"
    );
    ensure!(input.tags.len() <= 100, "Too many Anki tags");
    let tags = study_tags(input.tags)?;
    Ok(PreparedCard {
        audio: None,
        deck: input.deck,
        signature: format!("anki:{}:{}", input.guid, input.template_number),
        guid: input.guid,
        payload: serde_json::to_value(AnkiCard {
            kind: KIND.into(),
            prompt: input.prompt,
        })?,
        tags: tags.into_iter().collect(),
        css: input.css,
        front: input.front,
        back: input.back,
        template_number: input.template_number,
    })
}

pub(super) const MAX_MEDIA_FILE_BYTES: u64 = 32 * 1024 * 1024;
// JSON escaping can take six bytes per byte of the 5 MiB of permitted CSS and card faces.
const MAX_CARD_RECORD_BYTES: u64 = 32 * 1024 * 1024;
/// All card records of one package together, like its media.
pub(super) const MAX_CARD_RECORDS_BYTES: u64 = MAX_UNCOMPRESSED;
const MAX_MANIFEST_BYTES: u64 = 1024 * 1024;
pub(super) const MAX_PACKAGE_DECKS: usize = 200;

async fn read_media_file(path: &FilePath, remaining: &mut u64) -> Result<Vec<u8>> {
    let limit = MAX_MEDIA_FILE_BYTES.min(*remaining);
    let message = if limit == MAX_MEDIA_FILE_BYTES {
        "Anki media is too large"
    } else {
        "Anki package media exceeds the total size limit"
    };
    let file = tokio::fs::File::open(path).await?;
    let size = file.metadata().await?.len();
    ensure!(size <= limit, message);

    // Count actual bytes as well, even if the file grows after the metadata check.
    let mut bytes = Vec::with_capacity(size as usize);
    file.take(limit + 1).read_to_end(&mut bytes).await?;
    let read = bytes.len() as u64;
    ensure!(read <= limit, message);
    *remaining -= read;
    Ok(bytes)
}

/// Reads the next record of at most `limit` bytes and deducts its line from
/// the package's `remaining` total.
async fn read_card_record(
    reader: &mut (impl AsyncBufRead + Unpin),
    limit: u64,
    remaining: &mut u64,
) -> Result<Option<ImportedCard>> {
    let mut line = Vec::new();
    // Allow for CRLF as well as LF and an unterminated final record.
    if reader.take(limit + 2).read_until(b'\n', &mut line).await? == 0 {
        return Ok(None);
    }
    let payload = line
        .strip_suffix(b"\r\n")
        .or_else(|| line.strip_suffix(b"\n"))
        .unwrap_or(&line);
    ensure!(
        payload.len() as u64 <= limit,
        "Anki card record is too large"
    );
    let read = line.len() as u64;
    ensure!(
        read <= *remaining,
        "Anki package cards exceed the total size limit"
    );
    *remaining -= read;
    Ok(Some(serde_json::from_str(std::str::from_utf8(payload)?)?))
}

/// The manifest of a rendered package in `directory`, checked.
async fn read_manifest(directory: &FilePath) -> Result<PackageImport> {
    let mut manifest = Vec::new();
    tokio::fs::File::open(directory.join("manifest.json"))
        .await?
        .take(MAX_MANIFEST_BYTES + 1)
        .read_to_end(&mut manifest)
        .await?;
    ensure!(
        manifest.len() as u64 <= MAX_MANIFEST_BYTES,
        "Anki package manifest is too large"
    );
    let manifest: PackageImport = serde_json::from_slice(&manifest)?;
    ensure!(
        is_valid_package_hash(&manifest.package),
        "Invalid package fingerprint"
    );
    ensure!(!manifest.decks.is_empty(), "No Anki decks");
    ensure!(
        manifest.decks.len() <= MAX_PACKAGE_DECKS,
        "Anki package has more than {MAX_PACKAGE_DECKS} decks"
    );
    Ok(manifest)
}

fn check_deck_size(deck: &DeckImport) -> Result<()> {
    ensure!(
        (1..=MAX_CARDS as usize).contains(&deck.cards),
        "Invalid size for {}",
        deck.name
    );
    Ok(())
}

/// The next media file of `media`, with its name and type.
async fn next_media(
    media: &mut tokio::fs::ReadDir,
    remaining: &mut u64,
) -> Result<Option<(String, &'static str, Vec<u8>)>> {
    let Some(file) = media.next_entry().await? else {
        return Ok(None);
    };
    ensure!(file.file_type().await?.is_file(), "Invalid media entry");
    let name = file
        .file_name()
        .into_string()
        .map_err(|_| anyhow::anyhow!("Invalid media filename"))?;
    ensure!(
        !name.chars().any(char::is_control) && name.len() <= 255,
        "Invalid media filename"
    );
    let bytes = read_media_file(&file.path(), remaining).await?;
    let content_type = media_type(&name, &bytes)?;
    Ok(Some((name, content_type, bytes)))
}

/// Count `input` towards its deck in `seen`, refusing a card of no deck of
/// the manifest, one more than its deck announced, or a repeated card.
fn count_card(
    input: &ImportedCard,
    seen: &mut BTreeMap<String, (usize, usize)>,
    imported: &mut BTreeSet<(String, String, i32)>,
) -> Result<()> {
    let (expected, seen) = seen.get_mut(&input.deck).context("Unknown source deck")?;
    *seen += 1;
    ensure!(*seen <= *expected, "More cards than expected");
    ensure!(
        imported.insert((
            input.deck.clone(),
            input.guid.clone(),
            input.template_number
        )),
        "Duplicate Anki card"
    );
    Ok(())
}

/// A rendered package read and checked in full, for the library, which
/// writes it in one transaction.
pub(super) struct RenderedPackage {
    pub(super) package: String,
    /// The decks in manifest order, with the number of cards each announced.
    pub(super) decks: Vec<(String, usize)>,
    pub(super) media: Vec<(String, &'static str, Vec<u8>)>,
    pub(super) cards: Vec<PackageCard>,
    /// How many cards of each deck arrived.
    pub(super) seen: BTreeMap<String, usize>,
}

pub(super) enum PackageCard {
    Source(super::native_package::SourceCard),
    Prepared(PreparedCard),
}

/// Read the rendered package in `directory` with the checks
/// [`import_rendered_package`] makes before it writes, in its order. The
/// size limits keep the package within memory.
async fn read_rendered_package(directory: &FilePath) -> Result<RenderedPackage> {
    let manifest = read_manifest(directory).await?;
    let mut counts = BTreeMap::new();
    let mut decks = Vec::new();
    for deck in manifest.decks {
        check_deck_size(&deck)?;
        deck_name(&deck.name).map_err(|error| anyhow::anyhow!("{}", error.body.error))?;
        ensure!(
            counts.insert(deck.name.clone(), (deck.cards, 0)).is_none(),
            "Duplicate source deck"
        );
        decks.push((deck.name, deck.cards));
    }
    let mut remaining_media = MAX_UNCOMPRESSED;
    let mut media = Vec::new();
    let mut files = tokio::fs::read_dir(directory.join("media")).await?;
    while let Some(file) = next_media(&mut files, &mut remaining_media).await? {
        media.push(file);
    }
    let mut records =
        tokio::io::BufReader::new(tokio::fs::File::open(directory.join("cards.jsonl")).await?);
    let mut imported = BTreeSet::new();
    let mut remaining_cards = MAX_CARD_RECORDS_BYTES;
    let mut cards = Vec::new();
    while let Some(input) =
        read_card_record(&mut records, MAX_CARD_RECORD_BYTES, &mut remaining_cards).await?
    {
        count_card(&input, &mut counts, &mut imported)?;
        cards.push(PackageCard::Prepared(prepare_card(input)?));
    }
    Ok(RenderedPackage {
        package: manifest.package,
        decks,
        media,
        cards,
        seen: counts
            .into_iter()
            .map(|(name, (_, seen))| (name, seen))
            .collect(),
    })
}

/// Import an already-rendered package into the open SQLite library.
pub async fn import_rendered_into_library(
    library: &crate::sqlite_store::Store,
    directory: &FilePath,
) -> Result<Vec<(String, usize)>> {
    let package = read_rendered_package(directory).await?;
    Ok(super::sqlite::save_rendered_package(library, package, None)
        .await?
        .decks
        .into_iter()
        .map(|d| (d.name, d.cards))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Write};

    const MIB: u64 = 1024 * 1024;

    #[test]
    fn audio_replay_embeds_an_escaped_localized_label() {
        let face = AnkiCardFaceParts {
            xg2anki: false,
            audio: Some(super::super::audio::FaceAudio {
                clips: super::super::audio::CardAudio {
                    question: vec!["clip.wav".into()],
                    answer: vec![],
                },
                side: Side::Front,
            }),
            package: "a".repeat(64),
            css: String::new(),
            content: "[anki:play:q:0]".into(),
            template_number: 1,
        };
        let document = face.reviewer_body_with_play_label("Abspielen </script>");
        let (_, script) = document
            .split_once(r#"<script type="application/json">"#)
            .unwrap();
        let (payload, _) = script.split_once("</script>").unwrap();
        let settings: serde_json::Value = serde_json::from_str(payload).unwrap();
        assert_eq!(settings["play_label"], "Abspielen </script>");
        assert_eq!(settings["question"][0], "clip.wav");
    }

    #[tokio::test]
    async fn media_reads_enforce_individual_and_remaining_package_bytes() {
        let mut file = tempfile::NamedTempFile::new().unwrap();
        file.write_all(b"GIF89a").unwrap();
        let mut remaining = 12;
        for _ in 0..2 {
            assert_eq!(
                read_media_file(file.path(), &mut remaining).await.unwrap(),
                b"GIF89a"
            );
        }
        assert_eq!(remaining, 0);
        assert_eq!(
            read_media_file(file.path(), &mut remaining)
                .await
                .unwrap_err()
                .to_string(),
            "Anki package media exceeds the total size limit"
        );

        file.as_file().set_len(32 * MIB + 1).unwrap();
        let mut remaining = MAX_UNCOMPRESSED;
        assert_eq!(
            read_media_file(file.path(), &mut remaining)
                .await
                .unwrap_err()
                .to_string(),
            "Anki media is too large"
        );
        assert_eq!(remaining, MAX_UNCOMPRESSED);
    }

    #[tokio::test]
    async fn card_record_limit_excludes_line_endings() {
        let row = r#"{"guid":"x","template_number":1,"deck":"D","prompt":"","tags":[],"css":"","front":"Q","back":"A"}"#;
        let limit = row.len() as u64;
        let records = format!("{row}\r\n{row}\n{row}");
        let mut reader = records.as_bytes();
        let mut remaining = u64::MAX;
        for _ in 0..3 {
            assert_eq!(
                read_card_record(&mut reader, limit, &mut remaining)
                    .await
                    .unwrap()
                    .unwrap()
                    .guid,
                "x"
            );
        }
        assert!(
            read_card_record(&mut reader, limit, &mut remaining)
                .await
                .unwrap()
                .is_none()
        );
        // Line endings count towards the package total.
        assert_eq!(u64::MAX - remaining, records.len() as u64);
        for ending in ["", "\r\n", "\n"] {
            let oversized = format!("{row} {ending}");
            let mut unlimited = u64::MAX;
            let error = read_card_record(&mut oversized.as_bytes(), limit, &mut unlimited)
                .await
                .err()
                .unwrap();
            assert_eq!(error.to_string(), "Anki card record is too large");
        }
    }

    #[tokio::test]
    async fn card_records_share_one_package_total() {
        let row = r#"{"guid":"x","template_number":1,"deck":"D","prompt":"","tags":[],"css":"","front":"Q","back":"A"}"#;
        let records = format!("{row}\n{row}\n");
        let mut reader = records.as_bytes();
        // Room for the first line and less than the second.
        let mut remaining = records.len() as u64 - 1;
        assert!(
            read_card_record(&mut reader, row.len() as u64, &mut remaining)
                .await
                .unwrap()
                .is_some()
        );
        assert_eq!(remaining, row.len() as u64);
        let error = read_card_record(&mut reader, row.len() as u64, &mut remaining)
            .await
            .err()
            .unwrap();
        assert_eq!(
            error.to_string(),
            "Anki package cards exceed the total size limit"
        );
    }

    /// A package with a collection and one deflated entry of `size` zero bytes.
    /// With `claimed_size`, both ZIP headers of that entry claim that size.
    fn package(size: u32, claimed_size: Option<u32>) -> tempfile::NamedTempFile {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        zip.start_file("collection.anki21", options).unwrap();
        zip.write_all(b"SQLite format 3\0").unwrap();
        zip.start_file("0", options).unwrap();
        zip.write_all(&vec![0; size as usize]).unwrap();
        let mut bytes = zip.finish().unwrap().into_inner();
        if let Some(claimed) = claimed_size {
            // The uncompressed size is at offset 22 of a local file header and
            // at offset 24 of a central directory header.
            let mut patched = 0;
            for (signature, offset) in [(0x0403_4b50_u32, 22), (0x0201_4b50, 24)] {
                for start in 0..bytes.len() - offset - 4 {
                    let field = start + offset..start + offset + 4;
                    if bytes[start..start + 4] == signature.to_le_bytes()
                        && bytes[field.clone()] == size.to_le_bytes()
                    {
                        bytes[field].copy_from_slice(&claimed.to_le_bytes());
                        patched += 1;
                    }
                }
            }
            assert_eq!(patched, 2, "both headers of the entry are patched");
        }
        let mut file = tempfile::NamedTempFile::new().unwrap();
        file.write_all(&bytes).unwrap();
        file
    }

    #[test]
    fn package_size_counts_decompressed_bytes() {
        let honest = package(2 * MIB as u32, None);
        inspect_archive_within(honest.path(), 3 * MIB).unwrap();
        let error = inspect_archive_within(honest.path(), MIB).unwrap_err();
        assert_eq!(error.to_string(), "Uncompressed package exceeds 1 MiB");

        // Both headers claim 16 bytes, so summing them would accept it.
        let lying = package(2 * MIB as u32, Some(16));
        let mut archive = zip::ZipArchive::new(std::fs::File::open(lying.path()).unwrap()).unwrap();
        assert_eq!(archive.by_index_raw(1).unwrap().size(), 16);
        let error = inspect_archive_within(lying.path(), MIB).unwrap_err();
        assert_eq!(error.to_string(), "Uncompressed package exceeds 1 MiB");
    }

    #[test]
    fn package_needs_a_collection() {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        zip.start_file("media", zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(b"{}").unwrap();
        let mut file = tempfile::NamedTempFile::new().unwrap();
        file.write_all(&zip.finish().unwrap().into_inner()).unwrap();
        let error = inspect_archive(file.path()).unwrap_err();
        assert_eq!(error.to_string(), "No Anki collection in the package");
    }

    #[test]
    fn css_style_tag_breakout_is_escaped_case_insensitively() {
        let plain = ".card { color: #fff; }";
        assert!(matches!(
            escape_css_for_style_tag(plain),
            std::borrow::Cow::Borrowed(s) if s == plain
        ));

        let hostile = "body{} </style><script>alert(1)</script></STYLE></StYlE >";
        let html = AnkiCardFaceParts {
            xg2anki: false,
            audio: None,
            package: "a".repeat(64),
            css: hostile.into(),
            template_number: 2,
            content: "<p>Q</p>".into(),
        }
        .http_document();
        // Only the legitimate closing </style> tag before </head> may exist.
        assert_eq!(
            html.to_ascii_lowercase().matches("</style").count(),
            1,
            "unexpected </style breakout in {html}"
        );
        assert!(html.contains(r"<\/style><script>alert(1)</script><\/STYLE><\/StYlE >"));
    }
}
