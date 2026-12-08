//! Import the structured decision model emitted by NeonDojo APKG exports.
use super::super::*;
use super::collection_file::{MAX_DB_BYTES, with_notes_table};
use crate::domain_error::DomainError;
use std::{
    fs::Metadata,
    io::{self, Cursor},
    path::Path,
};
use tokio::{
    fs::File,
    io::{AsyncRead, AsyncReadExt, AsyncWrite},
};

async fn import_deck_apkg_bytes(
    state: &AppState,
    id: Uuid,
    bytes: axum::body::Bytes,
    permit: tokio::sync::OwnedSemaphorePermit,
) -> Result<AddCardsResult, crate::domain_error::DomainError> {
    let cards = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        read_package(&bytes)
    })
    .await
    .map_err(anyhow::Error::from)?
    .map_err(|error| {
        crate::domain_error::DomainError::invalid(format!(
            "Cannot import this Anki package: {error}"
        ))
    })?;
    let unique: BTreeMap<_, _> = cards
        .into_iter()
        .map(|(content, tags)| (card_signature(&content), (content, tags)))
        .collect();
    let written = write_cards_with_policy(
        state,
        id,
        unique,
        CardConflictPolicy::PreserveExistingPayload,
    )
    .await?;
    Ok(written.summary())
}

pub(crate) async fn import_deck_apkg_from_path(
    state: &AppState,
    id: Uuid,
    path: &Path,
) -> Result<AddCardsResult, DomainError> {
    check_package_path(path, MAX_DB_BYTES).await?;
    require_deck_in(state, id).await?;
    let permit = state
        .anki_limits
        .decision_imports
        .clone()
        .try_acquire_owned()
        .map_err(|_| {
            crate::domain_error::DomainError::too_many_requests(
                "Two Anki imports are already in progress",
            )
        })?;
    let mut bytes = Vec::new();
    copy_package_from_path(path, &mut bytes, MAX_DB_BYTES).await?;
    import_deck_apkg_bytes(state, id, axum::body::Bytes::from(bytes), permit).await
}

pub(super) async fn check_package_path(path: &Path, limit: u64) -> Result<(), DomainError> {
    let metadata = tokio::fs::metadata(path).await.map_err(|error| {
        if error.kind() == io::ErrorKind::NotFound {
            DomainError::missing()
        } else {
            package_io_error(error)
        }
    })?;
    check_package_metadata(&metadata, limit)
}

pub(super) async fn copy_package_from_path(
    path: &Path,
    destination: &mut (impl AsyncWrite + Unpin),
    limit: u64,
) -> Result<(), DomainError> {
    let mut options = File::options();
    options.read(true);
    // The path can change after the early metadata check. Opening a replacement
    // FIFO must not block while we obtain metadata from the actual source.
    #[cfg(unix)]
    options.custom_flags(libc::O_NONBLOCK);
    let source = options.open(path).await.map_err(package_io_error)?;
    let metadata = source.metadata().await.map_err(package_io_error)?;
    check_package_metadata(&metadata, limit)?;
    copy_package(source, destination, limit).await
}

fn check_package_metadata(metadata: &Metadata, limit: u64) -> Result<(), DomainError> {
    if !metadata.is_file() {
        return Err(DomainError::invalid("Select an Anki package file"));
    }
    if metadata.len() > limit {
        return Err(package_size_error(limit));
    }
    Ok(())
}

async fn copy_package(
    source: impl AsyncRead + Unpin,
    destination: &mut (impl AsyncWrite + Unpin),
    limit: u64,
) -> Result<(), DomainError> {
    let mut bounded = source.take(limit);
    let copied = tokio::io::copy(&mut bounded, destination)
        .await
        .map_err(package_io_error)?;
    if copied == limit
        && bounded
            .into_inner()
            .read(&mut [0])
            .await
            .map_err(package_io_error)?
            != 0
    {
        return Err(package_size_error(limit));
    }
    Ok(())
}

fn package_size_error(limit: u64) -> DomainError {
    DomainError::payload_too_large(format!(
        "Anki package exceeds {} MiB",
        limit / (1024 * 1024)
    ))
}

pub(super) fn package_io_error(error: io::Error) -> DomainError {
    DomainError::invalid(format!("Cannot read Anki package: {error}"))
}

pub(super) fn read_package(bytes: &[u8]) -> anyhow::Result<Vec<(CardContent, BTreeSet<String>)>> {
    with_notes_table(Cursor::new(bytes), read_decisions)
}

fn read_decisions(
    db: &rusqlite::Connection,
) -> anyhow::Result<Vec<(CardContent, BTreeSet<String>)>> {
    let mut statement = db.prepare("SELECT data,tags FROM notes LIMIT 1001")?;
    let mut rows = statement.query([])?;
    let mut cards = BTreeMap::new();
    let mut count = 0;
    while let Some(row) = rows.next()? {
        count += 1;
        anyhow::ensure!(count <= MAX_CARDS, "Package exceeds 1000 notes");
        let data: String = row.get(0)?;
        anyhow::ensure!(data.len() <= 65536, "Structured decision is too large");
        let mut content: CardContent = serde_json::from_str(&data)
            .map_err(|_| anyhow::anyhow!("Expected the NeonDojo structured decision model"))?;
        validate_decision(&content)?;
        CardSource::strip_local_refs(&mut content);
        let tags: String = row.get(1)?;
        let tags = topics::tags(tags.split_whitespace().map(str::to_owned).collect())
            .map_err(|e| anyhow::anyhow!("{}", e.1.error))?;
        cards.insert(card_signature(&content), (content, tags));
    }
    anyhow::ensure!(
        !cards.is_empty(),
        "Package contains no structured decisions"
    );
    Ok(cards.into_values().collect())
}

pub(super) fn validate_decision(content: &CardContent) -> anyhow::Result<()> {
    let position = &content.position;
    anyhow::ensure!(
        matches!(position.player, 0 | 1)
            && if content.solution.imported.is_some() {
                content
                    .solution
                    .plies
                    .is_none_or(|plies| (0..=64).contains(&plies))
            } else {
                content
                    .solution
                    .plies
                    // Decks exported before migration 0079 may carry
                    // GNUbg's native 0-ply; current depths are 1..5.
                    .is_some_and(|plies| (0..=5).contains(&plies))
            }
            && !content.solution.engine.trim().is_empty(),
        "Invalid decision metadata"
    );
    let valid = match content.kind.as_str() {
        "checker" => {
            crate::practice::validate_checker_context(position).is_ok()
                && has_usable_checker_solution(&content.solution)
                && content.solution.decision.as_ref().is_none_or(|decision| {
                    decision.kind == "checker"
                        && decision.player == position.player
                        && (decision.evaluation_status == "forced"
                            || (crate::match_analysis::evaluated_equities(decision).is_some()
                                && crate::move_assessments::after_play(position, &decision.best)
                                    .is_some()
                                && crate::move_assessments::after_play(position, &decision.played)
                                    .is_some()))
                })
                && content.solution.candidates.iter().all(|candidate| {
                    candidate.equity.is_finite()
                        && candidate.rank > 0
                        && crate::move_assessments::after_play(position, &candidate.notation)
                            .is_some()
                })
        }
        "cube_offer" | "cube_response" => {
            crate::practice::cube_context(position, content.kind == "cube_response").is_ok()
                && content.solution.decision.as_ref().is_some_and(|decision| {
                    let action = |value: &str| {
                        if content.kind == "cube_response" {
                            matches!(value, "take" | "drop")
                        } else {
                            matches!(value, "no double" | "double")
                        }
                    };
                    decision.kind == "cube"
                        && decision.player == position.player
                        && action(&decision.played)
                        && action(&decision.best)
                        && crate::match_analysis::evaluated_equities(decision).is_some()
                })
        }
        _ => false,
    };
    anyhow::ensure!(valid, "Invalid or unscorable backgammon decision");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain_error::ErrorKind;

    #[tokio::test]
    async fn package_copy_accepts_eof_at_or_before_limit() -> anyhow::Result<()> {
        for input in [b"ab".as_slice(), b"abc"] {
            let mut output = Vec::new();
            copy_package(input, &mut output, 3).await?;
            assert_eq!(output, input);
        }
        Ok(())
    }

    #[tokio::test]
    async fn package_copy_rejects_excess_without_writing_it() {
        let mut output = Vec::new();
        let error = copy_package(b"abcd".as_slice(), &mut output, 3)
            .await
            .unwrap_err();
        assert_eq!(error.kind, ErrorKind::PayloadTooLarge);
        assert_eq!(output, b"abc");
    }
}
