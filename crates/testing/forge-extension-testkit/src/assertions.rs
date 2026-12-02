//! Focused assertion helpers for extension harness diagnostics.

use crate::{HarnessError, HarnessResult};

pub fn assert_ok(result: HarnessResult<()>, context: &str) {
    if let Err(err) = result {
        panic!("{context}: {err}");
    }
}

pub fn assert_err_contains(result: HarnessResult<()>, needle: &str, context: &str) {
    match result {
        Ok(()) => panic!("{context}: expected error containing `{needle}`"),
        Err(err) => {
            let text = err.to_string();
            assert!(
                text.contains(needle),
                "{context}: expected `{needle}` in `{text}`"
            );
        }
    }
}

pub fn assert_harness_code(result: HarnessResult<()>, code: &str) {
    match result {
        Ok(()) => panic!("expected harness error `{code}`"),
        Err(HarnessError::Failed { code: got, .. }) => {
            assert_eq!(got, code, "unexpected harness code");
        }
    }
}
