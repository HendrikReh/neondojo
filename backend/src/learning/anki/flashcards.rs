//! Rendered Anki cards share the ordinary deck and review tables. Card faces and
//! media are loaded separately from card lists and the learning queue.
use super::super::*;
use crate::json_errors::Multipart;
use anyhow::{Context, Result, ensure};
use axum::extract::DefaultBodyLimit;
use axum::response::Response;
use sqlx::{PgConnection, Postgres, Transaction};
use std::{ffi::OsString, path::Path as FilePath, process::Stdio, time::Duration};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncReadExt, AsyncWriteExt};

pub(super) const MAX_UPLOAD: usize = 128 * 1024 * 1024;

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

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/cards/{id}/anki/{side}", get(face))
        .route("/api/anki-media/{package}/{name}", get(media))
        .route(
            "/api/study/anki-imports",
            post(upload).layer(DefaultBodyLimit::max(MAX_UPLOAD + 64 * 1024)),
        )
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ImportedAnkiDeck {
    pub name: String,
    pub cards: usize,
}

#[derive(Debug, Clone)]
pub struct AnkiMediaBlob {
    pub content_type: String,
    pub bytes: Vec<u8>,
}

fn renderer_python(configured: Option<OsString>, home: Option<&FilePath>) -> OsString {
    if let Some(python) = configured {
        return python;
    }
    if cfg!(target_os = "macos")
        && let Some(home) = home
    {
        let python = home.join("Library/Application Support/AnkiProgramFiles/.venv/bin/python");
        if python.is_file() {
            return python.into_os_string();
        }
    }
    "python3".into()
}

async fn import_package_file_inner(
    state: &AppState,
    directory: crate::async_temp_dir::AsyncTempDir,
    package: std::path::PathBuf,
    permit: tokio::sync::OwnedSemaphorePermit,
    with_progress: bool,
) -> Result<Vec<ImportedAnkiDeck>, crate::domain_error::DomainError> {
    let inspected = package.clone();
    let (directory, inspection, _permit) =
        tokio::task::spawn_blocking(move || (directory, inspect_archive(&inspected), permit))
            .await
            .map_err(anyhow::Error::from)?;
    inspection.map_err(|error| {
        crate::domain_error::DomainError::invalid(format!("Invalid Anki package: {error}"))
    })?;
    if let Some(library) = state.library() {
        // A cancelled caller must leave the import permit and temporary file
        // with the blocking ZIP reader until it finishes.
        let (_directory, _permit, result) = tokio::task::spawn_blocking(move || {
            (
                directory,
                _permit,
                super::native_package::read(&package, with_progress),
            )
        })
        .await
        .map_err(anyhow::Error::from)?;
        let (package, source) = result.map_err(|e| {
            crate::domain_error::DomainError::invalid(format!(
                "Cannot import this Anki package: {e:#}"
            ))
        })?;
        return import_result(super::sqlite::save_rendered_package(library, package, source).await);
    }
    if with_progress {
        return Err(crate::domain_error::DomainError::invalid(
            "Importing Anki learning progress requires a SQLite library",
        ));
    }
    let configured = state
        .anki_python
        .clone()
        .or_else(|| std::env::var_os("NEONDOJO_ANKI_PYTHON"));
    let python = tokio::task::spawn_blocking(move || {
        renderer_python(configured, std::env::home_dir().as_deref())
    })
    .await
    .map_err(anyhow::Error::from)?;
    let output = directory.path().join("rendered");
    tokio::fs::create_dir(&output)
        .await
        .map_err(anyhow::Error::from)?;
    let mut renderer = tokio::process::Command::new(python)
        .arg("-I")
        .arg("-c")
        .arg(include_str!("../../../../tools/import_anki_flashcards.py"))
        .arg(&package)
        .arg("--render-to")
        .arg(&output)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .env_remove("DATABASE_URL")
        .kill_on_drop(true)
        .spawn()
        .map_err(|_| renderer_unavailable())?;
    let status = tokio::time::timeout(Duration::from_secs(90), renderer.wait())
        .await
        .map_err(|_| {
            ApiError(
                StatusCode::GATEWAY_TIMEOUT,
                "Anki package rendering timed out".into(),
            )
        })?
        .map_err(anyhow::Error::from)?;
    if status.code() == Some(3) {
        return Err(renderer_unavailable().into());
    }
    if !status.success() {
        return Err(crate::domain_error::DomainError::invalid(
            "Anki could not render this package",
        ));
    }
    import_result(import_rendered_package(&state.pool, &output).await)
}

fn import_result(
    result: Result<Vec<(String, usize)>>,
) -> Result<Vec<ImportedAnkiDeck>, crate::domain_error::DomainError> {
    let decks = result.map_err(|error| {
        if error.is::<sqlx::Error>() || error.is::<rusqlite::Error>() {
            crate::domain_error::DomainError::from(error)
        } else {
            crate::domain_error::DomainError::invalid(format!(
                "Cannot import this Anki package: {error}"
            ))
        }
    })?;
    Ok(decks
        .into_iter()
        .map(|(name, cards)| ImportedAnkiDeck { name, cards })
        .collect())
}

pub(crate) async fn import_anki_package_from_path(
    state: &AppState,
    path: &FilePath,
    with_progress: bool,
) -> Result<Vec<ImportedAnkiDeck>, crate::domain_error::DomainError> {
    let metadata = tokio::fs::metadata(path).await.map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            crate::domain_error::DomainError::missing()
        } else {
            crate::domain_error::DomainError::invalid(format!("Cannot read Anki package: {error}"))
        }
    })?;
    if !metadata.is_file() {
        return Err(crate::domain_error::DomainError::invalid(
            "Select an Anki package file",
        ));
    }
    if metadata.len() > MAX_UPLOAD as u64 {
        return Err(crate::domain_error::DomainError::payload_too_large(
            "Anki package exceeds 128 MiB",
        ));
    }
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
    tokio::fs::copy(path, &package).await.map_err(|error| {
        crate::domain_error::DomainError::invalid(format!("Cannot read Anki package: {error}"))
    })?;
    import_package_file_inner(state, directory, package, permit, with_progress).await
}

#[utoipa::path(post,path="/api/study/anki-imports",operation_id="upload_anki_import",request_body(content=super::import::AnkiUpload,content_type="multipart/form-data"),
    responses((status=201,body=Vec<ImportedAnkiDeck>),(status=413,body=ErrorBody),(status=422,body=ErrorBody),(status=429,body=ErrorBody),(status=503,body=ErrorBody),(status=504,body=ErrorBody)),tag="Learning")]
pub(in crate::learning) async fn upload(
    State(state): State<AppState>,
    Multipart(mut multipart): Multipart,
) -> ApiResult<(StatusCode, Json<Vec<ImportedAnkiDeck>>)> {
    let permit = state
        .anki_limits
        .package_import
        .clone()
        .try_acquire_owned()
        .map_err(|_| {
            ApiError(
                StatusCode::TOO_MANY_REQUESTS,
                "An Anki package import is already running".into(),
            )
        })?;
    let mut field = multipart
        .next_field()
        .await
        .map_err(|error| ApiError(error.status(), error.body_text().into()))?
        .filter(|field| field.name() == Some("file"))
        .ok_or_else(|| ApiError::invalid("Select an Anki package"))?;
    let directory = crate::async_temp_dir::AsyncTempDir::new().await?;
    let package = directory.path().join("upload.apkg");
    let mut file = tokio::fs::File::create(&package)
        .await
        .map_err(anyhow::Error::from)?;
    let mut size = 0;
    while let Some(chunk) = field
        .chunk()
        .await
        .map_err(|error| ApiError(error.status(), error.body_text().into()))?
    {
        size += chunk.len();
        if size > MAX_UPLOAD {
            return Err(ApiError(
                StatusCode::PAYLOAD_TOO_LARGE,
                "Anki package exceeds 128 MiB".into(),
            ));
        }
        file.write_all(&chunk).await.map_err(anyhow::Error::from)?;
    }
    file.flush().await.map_err(anyhow::Error::from)?;
    drop(file);
    let decks = import_package_file_inner(&state, directory, package, permit, false).await?;
    Ok((StatusCode::CREATED, Json(decks)))
}

fn renderer_unavailable() -> ApiError {
    ApiError(
        StatusCode::SERVICE_UNAVAILABLE,
        "Install the Anki Python package and set NEONDOJO_ANKI_PYTHON to its Python interpreter"
            .into(),
    )
}

/// Upper bound for the decompressed contents of an uploaded package.
pub(super) const MAX_UNCOMPRESSED: u64 = 512 * 1024 * 1024;

fn inspect_archive(path: &FilePath) -> Result<()> {
    inspect_archive_within(path, MAX_UNCOMPRESSED)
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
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
#[derive(Debug, FromRow)]
pub struct AnkiCardFaceParts {
    #[sqlx(skip)]
    pub audio: Option<super::audio::FaceAudio>,
    pub package: String,
    pub css: String,
    pub content: String,
    pub template_number: i32,
}

pub fn is_valid_package_hash(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit())
}

impl AnkiCardFaceParts {
    pub fn style_text(&self) -> std::borrow::Cow<'_, str> {
        escape_css_for_style_tag(&self.css)
    }

    /// Shared by the HTTP and native WebKit document shells.
    pub fn reviewer_body(&self) -> std::borrow::Cow<'_, str> {
        let Some(audio) = &self.audio else {
            return (&self.content).into();
        };
        // The HTML parser treats a closing script tag inside JSON as markup.
        let data = serde_json::to_string(audio)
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
        let base = if is_valid_package_hash(&self.package) {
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
    if let Some(library) = state.library() {
        return super::sqlite::card_face(library, card_id, side)
            .await?
            .ok_or_else(crate::domain_error::DomainError::missing);
    }
    sqlx::query_as::<_, AnkiCardFaceParts>(
        "SELECT package, css, CASE WHEN $2 THEN back ELSE front END AS content, template_number
         FROM anki_card_faces WHERE card_id=$1",
    )
    .bind(card_id)
    .bind(side == Side::Back)
    .fetch_optional(&state.pool)
    .await
    .map_err(anyhow::Error::from)?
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

#[utoipa::path(get, path="/api/cards/{id}/anki/{side}", params(("id"=Uuid,Path),("side"=Side,Path)),
    responses((status=200, content_type="text/html", body=String), (status=404, body=ErrorBody)), tag="Learning")]
pub(in crate::learning) async fn face(
    State(state): State<AppState>,
    Path((id, side)): Path<(Uuid, Side)>,
) -> ApiResult<Response> {
    let html = load_card_face_parts(&state, id, side)
        .await?
        .http_document();
    Ok((
        [
            (header::CONTENT_TYPE, "text/html; charset=utf-8"),
            (header::CONTENT_SECURITY_POLICY, "sandbox allow-scripts; default-src 'none'; base-uri 'self'; form-action 'none'; frame-ancestors 'self'; img-src 'self' data:; media-src 'self' data:; style-src 'unsafe-inline'; script-src 'unsafe-inline'"),
            (header::REFERRER_POLICY, "no-referrer"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        html,
    )
        .into_response())
}

pub(crate) async fn load_media_blob(
    state: &AppState,
    package: &str,
    name: &str,
) -> Result<AnkiMediaBlob, crate::domain_error::DomainError> {
    if let Some(library) = state.library() {
        return super::sqlite::media(library, package.to_owned(), name.to_owned())
            .await?
            .ok_or_else(crate::domain_error::DomainError::missing);
    }
    let (content_type, bytes): (String, Vec<u8>) =
        sqlx::query_as("SELECT content_type,content FROM anki_media WHERE package=$1 AND name=$2")
            .bind(package)
            .bind(name)
            .fetch_optional(&state.pool)
            .await
            .map_err(anyhow::Error::from)?
            .ok_or_else(crate::domain_error::DomainError::missing)?;
    Ok(AnkiMediaBlob {
        content_type,
        bytes,
    })
}

#[utoipa::path(get, path="/api/anki-media/{package}/{name}", params(("package"=String,Path),("name"=String,Path)),
    responses((status=200, description="Anki media bytes", body=Vec<u8>), (status=404, body=ErrorBody)), tag="Learning")]
pub(in crate::learning) async fn media(
    State(state): State<AppState>,
    Path((package, name)): Path<(String, String)>,
) -> ApiResult<Response> {
    let blob = load_media_blob(&state, &package, &name).await?;
    Ok((
        [
            (header::CONTENT_TYPE, blob.content_type.as_str()),
            (
                header::CONTENT_SECURITY_POLICY,
                "default-src 'none'; sandbox",
            ),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (
                header::CACHE_CONTROL,
                "private, max-age=31536000, immutable",
            ),
        ],
        blob.bytes,
    )
        .into_response())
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
    let mut tags = BTreeSet::new();
    for tag in input.tags {
        // A comma separates terms in the NeonDojo topic filter.
        let tag = tag.replace(',', " ");
        tags.extend(topics::tags(vec![tag]).map_err(|error| anyhow::anyhow!("{}", error.1.error))?);
    }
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

async fn save_card(
    tx: &mut PgConnection,
    package: &str,
    input: ImportedCard,
    deck_id: Uuid,
) -> Result<bool> {
    let card = prepare_card(input)?;
    let candidate = Uuid::new_v4();
    let card_id: Uuid = sqlx::query_scalar(
        "INSERT INTO learning_cards(id,signature,payload,tags) VALUES($1,$2,$3,$4)
         ON CONFLICT(signature) DO UPDATE SET payload=EXCLUDED.payload RETURNING id",
    )
    .bind(candidate)
    .bind(&card.signature)
    .bind(&card.payload)
    .bind(card.tags)
    .fetch_one(&mut *tx)
    .await?;
    let updated = sqlx::query(
        "INSERT INTO anki_card_faces(card_id,package,css,front,back,template_number)
         VALUES($1,$2,$3,$4,$5,$6)
         ON CONFLICT(card_id) DO UPDATE SET package=EXCLUDED.package,css=EXCLUDED.css,
           front=EXCLUDED.front,back=EXCLUDED.back,template_number=EXCLUDED.template_number
         WHERE anki_card_faces IS DISTINCT FROM EXCLUDED",
    )
    .bind(card_id)
    .bind(package)
    .bind(card.css)
    .bind(card.front)
    .bind(card.back)
    .bind(card.template_number)
    .execute(&mut *tx)
    .await?;
    if card_id != candidate && updated.rows_affected() > 0 {
        sqlx::query("UPDATE learning_cards SET version=version+1,updated_at=now() WHERE id=$1")
            .bind(card_id)
            .execute(&mut *tx)
            .await?;
    }
    let membership =
        sqlx::query("INSERT INTO deck_cards(deck_id,card_id) VALUES($1,$2) ON CONFLICT DO NOTHING")
            .bind(deck_id)
            .bind(card_id)
            .execute(&mut *tx)
            .await?;
    Ok(membership.rows_affected() == 1)
}

async fn source_deck(tx: &mut Transaction<'_, Postgres>, name: &str) -> Result<Uuid> {
    deck_name(name).map_err(|error| anyhow::anyhow!("{}", error.1.error))?;
    if let Some(id) =
        sqlx::query_scalar("SELECT deck_id FROM anki_source_decks WHERE source_name=$1")
            .bind(name)
            .fetch_optional(&mut **tx)
            .await?
    {
        sqlx::query("SELECT id FROM decks WHERE id=$1 FOR UPDATE")
            .bind(id)
            .fetch_one(&mut **tx)
            .await?;
        return Ok(id);
    }
    let id = Uuid::new_v4();
    sqlx::query("INSERT INTO decks(id,name) VALUES($1,$2)")
        .bind(id)
        .bind(name)
        .execute(&mut **tx)
        .await?;
    sqlx::query("INSERT INTO anki_source_decks(source_name,deck_id) VALUES($1,$2)")
        .bind(name)
        .bind(id)
        .execute(&mut **tx)
        .await?;
    Ok(id)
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

/// Import an Anki collection prepared by tools/import_anki_flashcards.py.
pub async fn import_rendered_package(
    pool: &PgPool,
    directory: &FilePath,
) -> Result<Vec<(String, usize)>> {
    let manifest = read_manifest(directory).await?;
    let mut tx = pool.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock($1)")
        .bind(crate::advisory_locks::ANKI_PACKAGE_IMPORT)
        .execute(&mut *tx)
        .await?;
    let mut decks = BTreeMap::new();
    let mut counts = BTreeMap::new();
    for deck in manifest.decks {
        check_deck_size(&deck)?;
        let id = source_deck(&mut tx, &deck.name).await?;
        ensure!(
            decks.insert(deck.name.clone(), (id, false)).is_none(),
            "Duplicate source deck"
        );
        counts.insert(deck.name, (deck.cards, 0));
    }

    let mut remaining_media = MAX_UNCOMPRESSED;
    let mut media = tokio::fs::read_dir(directory.join("media")).await?;
    while let Some((name, content_type, bytes)) =
        next_media(&mut media, &mut remaining_media).await?
    {
        sqlx::query("INSERT INTO anki_media(package,name,content_type,content) VALUES($1,$2,$3,$4) ON CONFLICT DO NOTHING")
            .bind(&manifest.package)
            .bind(name)
            .bind(content_type)
            .bind(bytes)
            .execute(&mut *tx)
            .await?;
    }

    let mut cards =
        tokio::io::BufReader::new(tokio::fs::File::open(directory.join("cards.jsonl")).await?);
    let mut imported = BTreeSet::new();
    let mut remaining_cards = MAX_CARD_RECORDS_BYTES;
    while let Some(input) =
        read_card_record(&mut cards, MAX_CARD_RECORD_BYTES, &mut remaining_cards).await?
    {
        count_card(&input, &mut counts, &mut imported)?;
        let (deck_id, added) = decks.get_mut(&input.deck).context("Unknown source deck")?;
        *added |= save_card(&mut tx, &manifest.package, input, *deck_id).await?;
    }
    let mut imported = Vec::new();
    for (name, (id, added)) in decks {
        let (expected, seen) = counts[&name];
        ensure!(
            seen == expected,
            "Incomplete deck {name}: {seen}/{expected}"
        );
        check_deck_capacity(&mut tx, id)
            .await
            .map_err(|error| anyhow::anyhow!("{}", error.1.error))?;
        if added {
            sqlx::query("UPDATE decks SET version=version+1 WHERE id=$1")
                .bind(id)
                .execute(&mut *tx)
                .await?;
        }
        imported.push((name, seen));
    }
    tx.commit().await?;
    Ok(imported)
}

/// Package contents prepared for a single SQLite import transaction.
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
    #[cfg(test)]
    Prepared(PreparedCard),
}

/// Read the rendered package in `directory` with the checks
/// [`import_rendered_package`] makes before it writes, in its order. The
/// size limits keep the package within memory.
#[cfg(test)]
async fn read_rendered_package(directory: &FilePath) -> Result<RenderedPackage> {
    let manifest = read_manifest(directory).await?;
    let mut counts = BTreeMap::new();
    let mut decks = Vec::new();
    for deck in manifest.decks {
        check_deck_size(&deck)?;
        deck_name(&deck.name).map_err(|error| anyhow::anyhow!("{}", error.1.error))?;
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

/// Exercise the old rendered-package write contract against both stores.
#[cfg(test)]
pub(crate) async fn import_staged_fixture(
    state: &AppState,
    directory: &FilePath,
    path: &FilePath,
) -> Result<Vec<ImportedAnkiDeck>, crate::domain_error::DomainError> {
    let result = async {
        let rendered = read_rendered_package(directory).await?;
        let source = super::source_model::SourceModel::read(path)?;
        super::sqlite::save_rendered_package(state.library().unwrap(), rendered, source).await
    }
    .await;
    import_result(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Write};

    const MIB: u64 = 1024 * 1024;

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_anki_import_uses_the_installed_renderer_unless_configured() {
        let home = tempfile::tempdir().unwrap();
        let path = home
            .path()
            .join("Library/Application Support/AnkiProgramFiles/.venv/bin/python");
        assert_eq!(renderer_python(None, Some(home.path())), "python3");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::File::create(&path).unwrap();
        assert_eq!(renderer_python(None, Some(home.path())), path.as_os_str());
        let configured = OsString::from("/custom/anki/bin/python");
        assert_eq!(
            renderer_python(Some(configured.clone()), Some(home.path())),
            configured
        );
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
