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

fn check_version(expected_version: i64) -> DomainResult<()> {
    if expected_version < 1 {
        return Err(DomainError::invalid("expected_version must be positive"));
    }
    Ok(())
}

pub(crate) async fn list_saved_filters<D: FilterDefinition>(
    s: &AppState,
) -> DomainResult<Vec<SavedFilter<D>>> {
    super::sqlite::list(s.library()).await
}

pub(crate) async fn create_saved_filter<D: FilterDefinition>(
    s: &AppState,
    input: CreateFilter<D>,
) -> DomainResult<SavedFilter<D>> {
    let name = validate_name(input.name)?;
    let definition = input.definition.validate()?;
    super::sqlite::create(s.library(), name, definition).await
}

pub(crate) async fn update_saved_filter<D: FilterDefinition>(
    s: &AppState,
    id: Uuid,
    input: UpdateFilter<D>,
) -> DomainResult<SavedFilter<D>> {
    let name = validate_name(input.name)?;
    let definition = input.definition.validate()?;
    check_version(input.expected_version)?;
    super::sqlite::update(s.library(), id, name, definition, input.expected_version).await
}

pub(crate) async fn delete_saved_filter<D: FilterDefinition>(
    s: &AppState,
    id: Uuid,
    expected_version: i64,
) -> DomainResult<()> {
    check_version(expected_version)?;
    super::sqlite::delete::<D>(s.library(), id, expected_version).await
}
