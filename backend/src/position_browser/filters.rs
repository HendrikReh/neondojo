use super::*;

pub(super) fn validate_name(name: String) -> DomainResult<String> {
    let name = name.trim().to_owned();
    if name.is_empty() || name.chars().count() > 120 || name.chars().any(char::is_control) {
        return Err(DomainError::invalid(
            "Filter name must be 1–120 characters without control characters",
        ));
    }
    Ok(name)
}

pub(crate) async fn list_saved_filters(
    s: &AppState,
) -> Result<Vec<SavedPositionFilter>, crate::domain_error::DomainError> {
    super::sqlite::list(s.library()).await
}

pub(crate) async fn create_saved_filter(
    s: &AppState,
    input: CreatePositionFilter,
) -> Result<SavedPositionFilter, crate::domain_error::DomainError> {
    let name = validate_name(input.name)?;
    let definition = input.definition.validate()?;
    super::sqlite::create(s.library(), name, definition).await
}

pub(crate) async fn update_saved_filter(
    s: &AppState,
    id: Uuid,
    input: UpdatePositionFilter,
) -> Result<SavedPositionFilter, crate::domain_error::DomainError> {
    let name = validate_name(input.name)?;
    let definition = input.definition.validate()?;
    if input.expected_version < 1 {
        return Err(crate::domain_error::DomainError::invalid(
            "expected_version must be positive",
        ));
    }
    super::sqlite::update(s.library(), id, name, definition, input.expected_version).await
}

pub(crate) async fn delete_saved_filter(
    s: &AppState,
    id: Uuid,
    expected_version: i64,
) -> Result<(), crate::domain_error::DomainError> {
    if expected_version < 1 {
        return Err(crate::domain_error::DomainError::invalid(
            "expected_version must be positive",
        ));
    }
    super::sqlite::delete(s.library(), "positions", id, expected_version).await
}

pub(crate) async fn list_saved_decision_searches(
    s: &AppState,
) -> Result<Vec<SavedDecisionSearch>, crate::domain_error::DomainError> {
    super::sqlite::list_decisions(s.library()).await
}

pub(crate) async fn create_saved_decision_search(
    s: &AppState,
    input: CreateDecisionSearch,
) -> Result<SavedDecisionSearch, crate::domain_error::DomainError> {
    let name = validate_name(input.name)?;
    let definition = input.definition.validate()?;
    super::sqlite::create_decision(s.library(), name, definition).await
}

pub(crate) async fn update_saved_decision_search(
    s: &AppState,
    id: Uuid,
    input: UpdateDecisionSearch,
) -> Result<SavedDecisionSearch, crate::domain_error::DomainError> {
    let name = validate_name(input.name)?;
    let definition = input.definition.validate()?;
    if input.expected_version < 1 {
        return Err(crate::domain_error::DomainError::invalid(
            "expected_version must be positive",
        ));
    }
    super::sqlite::update_decision(s.library(), id, name, definition, input.expected_version).await
}

pub(crate) async fn delete_saved_decision_search(
    s: &AppState,
    id: Uuid,
    expected_version: i64,
) -> Result<(), crate::domain_error::DomainError> {
    if expected_version < 1 {
        return Err(crate::domain_error::DomainError::invalid(
            "expected_version must be positive",
        ));
    }
    super::sqlite::delete(s.library(), "decisions", id, expected_version).await
}

pub(crate) async fn list_saved_library_filters(
    s: &AppState,
) -> Result<Vec<SavedLibraryFilter>, crate::domain_error::DomainError> {
    super::sqlite::list_library(s.library()).await
}

pub(crate) async fn create_saved_library_filter(
    s: &AppState,
    input: CreateLibraryFilter,
) -> Result<SavedLibraryFilter, crate::domain_error::DomainError> {
    let name = validate_name(input.name)?;
    let definition = input.definition.validate()?;
    super::sqlite::create_library(s.library(), name, definition).await
}

pub(crate) async fn update_saved_library_filter(
    s: &AppState,
    id: Uuid,
    input: UpdateLibraryFilter,
) -> Result<SavedLibraryFilter, crate::domain_error::DomainError> {
    let name = validate_name(input.name)?;
    let definition = input.definition.validate()?;
    if input.expected_version < 1 {
        return Err(crate::domain_error::DomainError::invalid(
            "expected_version must be positive",
        ));
    }
    super::sqlite::update_library(s.library(), id, name, definition, input.expected_version).await
}

pub(crate) async fn delete_saved_library_filter(
    s: &AppState,
    id: Uuid,
    expected_version: i64,
) -> Result<(), crate::domain_error::DomainError> {
    if expected_version < 1 {
        return Err(crate::domain_error::DomainError::invalid(
            "expected_version must be positive",
        ));
    }
    super::sqlite::delete(s.library(), "library", id, expected_version).await
}
