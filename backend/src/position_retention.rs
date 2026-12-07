//! Bounded provenance hosts for saved occurrences whose source match is deleted.
use uuid::Uuid;

pub(crate) const COLLECTION_DATABASE_ID: Uuid = Uuid::from_u128(2);




pub(crate) mod sqlite;

#[cfg(test)]
mod tests;
