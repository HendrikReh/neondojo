//! Versioned, derived checker projections for indexed saved-position filters.
//! Original imported records stay immutable; Rust projection owns every rule.

pub(crate) mod sqlite;

pub(crate) const REVISION: i32 = 3;

// OFFSET 0 keeps the primary-record lookup local to each saved position.



