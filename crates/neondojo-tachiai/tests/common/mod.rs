//! Shared by the oracle tests.

use std::fmt::Display;

/// Reports that a check cannot run because BGBlitz or a reference file is
/// missing. With `TACHIAI_ORACLE_REQUIRED` set that fails the test:
/// `tools/verify_local.sh --tachiai` sets it, so that no commit is verified
/// on checks that did not run.
pub fn skipped(reason: impl Display) {
    assert!(
        std::env::var_os("TACHIAI_ORACLE_REQUIRED").is_none(),
        "a required check cannot run: {reason}"
    );
    eprintln!("skipped: {reason}");
}
