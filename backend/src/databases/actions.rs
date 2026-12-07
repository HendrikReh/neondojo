use super::*;

pub(crate) mod sqlite;




pub(super) fn action_item(
    id: Uuid,
    status: &str,
    created: Option<Uuid>,
    existing: Option<Uuid>,
) -> ActionItem {
    ActionItem {
        match_id: id,
        status: status.into(),
        created_id: created,
        existing_id: existing,
        error: None,
        error_code: None,
    }
}




