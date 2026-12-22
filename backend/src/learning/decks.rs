use super::*;

pub(super) async fn require_deck_in(state: &AppState, id: Uuid) -> DomainResult<()> {
    super::sqlite::require_deck(state.library(), id).await
}

pub(super) fn deck_name(name: &str) -> DomainResult<&str> {
    let name = name.trim();
    if name.is_empty() || name.len() > 120 || name.chars().any(char::is_control) {
        return Err(DomainError::invalid(
            "Deck name must be 1–120 bytes without control characters",
        ));
    }
    Ok(name)
}
