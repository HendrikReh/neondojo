//! Shared text matching for SQLite search queries.

/// Build a lowercased substring pattern with literal LIKE metacharacters.
pub(crate) fn literal_pattern(value: &str) -> String {
    format!(
        "%{}%",
        value
            .to_lowercase()
            .replace('\\', "\\\\")
            .replace('%', "\\%")
            .replace('_', "\\_")
    )
}

/// Numbered pages are one-based. Cursor callers retain their existing order and contract.
pub(crate) fn page_offset(
    page: Option<i64>,
    has_cursor: bool,
    limit: i64,
) -> crate::domain_error::DomainResult<Option<i64>> {
    page.map(|page| {
        if has_cursor {
            return Err(crate::domain_error::DomainError::invalid(
                "Use either page or after",
            ));
        }
        page.checked_sub(1)
            .filter(|index| *index >= 0)
            .and_then(|index| index.checked_mul(limit))
            .ok_or_else(|| crate::domain_error::DomainError::invalid("Invalid page number"))
    })
    .transpose()
}
