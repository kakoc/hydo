//! The finding key (docs/design/ci.md section 4.2): what identifies "the same finding" across
//! commits. Fingerprints cannot (a changed line of a service changes them all) and schedules
//! cannot (several schedules hit one bug, and the minimal one moves when the code changes). What
//! stays is **what the check said**: the key is made from the finding's kind and its normalized
//! statement, `f1:<kind>:<first 10 hex of sha256(statement)>`. `f1` is the key's version, raised
//! if the normalization ever changes, so that old and new keys are never compared silently.
//!
//! The statement:
//!
//! | kind | statement |
//! |---|---|
//! | `invariant`, `history-check`, `assertion` (a VIOLATION verdict) | the verdict's signature as the explorer forms it (numbers as `#`, up to ` order=`); when the verdict names a bracketed property id (`[shop.no_double_charge]`), only `VIOLATION [<id>]`, so rewording a check's message keeps its key |
//! | `run-error` (an ERROR or TIMEOUT verdict) | the verdict's signature |
//! | `error-log` | the error kind's 12-hex signature |
//!
//! The fault classes that led to a finding are attributes of it, not part of the key.
//!
//! It lives in the explorer since Milestone 400, which leaves out the failures of known keys
//! (`hydo explore --known-findings`); `hydo ci` uses it from here.

use sha2::{Digest, Sha256};

/// The key version.
pub const VERSION: &str = "f1";

/// A failing verdict's finding: (kind, title, key). None for a passing verdict.
pub fn of_verdict(
    verdict: &str,
    findings: &[hydo_results::Finding],
) -> Option<(String, String, String)> {
    let vk = hydo_engine::protocol::verdict_kind(verdict);
    if vk == "ok" {
        return None;
    }
    let title = crate::report::sig_key(verdict);
    let kind = if vk == "violation" {
        // the verdict's own source when the run says which check failed (an invariant first)
        let failed = |k: &str| {
            findings
                .iter()
                .any(|f| f.kind == k && f.status == hydo_results::status::VIOLATION)
        };
        if failed(hydo_results::kind::INVARIANT) {
            hydo_results::kind::INVARIANT
        } else if failed(hydo_results::kind::HISTORY_CHECK) {
            hydo_results::kind::HISTORY_CHECK
        } else if failed(hydo_results::kind::ASSERTION) {
            hydo_results::kind::ASSERTION
        } else {
            hydo_results::kind::INVARIANT
        }
    } else {
        "run-error"
    };
    let statement = statement(kind, &title);
    Some((kind.to_string(), title, key(kind, &statement)))
}

/// The statement a key is made from (the table above).
pub fn statement(kind: &str, title: &str) -> String {
    if kind != "run-error" && kind != hydo_results::kind::ERROR_LOG {
        if let Some(id) = property_id(title) {
            return format!("VIOLATION [{id}]");
        }
    }
    title.to_string()
}

/// The first bracketed property id in a verdict (`[shop.no_double_charge]`): letters, digits and
/// `._-`, with at least one letter. `[#]` (a number made `#`) is not one.
pub fn property_id(text: &str) -> Option<&str> {
    let mut rest = text;
    while let Some(i) = rest.find('[') {
        let after = &rest[i + 1..];
        let j = after.find(']')?;
        let id = &after[..j];
        if !id.is_empty()
            && id.chars().any(|c| c.is_ascii_alphabetic())
            && id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        {
            return Some(id);
        }
        rest = &after[j + 1..];
    }
    None
}

/// `f1:<kind>:<first 10 hex of sha256(statement)>`.
pub fn key(kind: &str, statement: &str) -> String {
    let h = Sha256::digest(statement.as_bytes());
    let hex: String = h.iter().map(|b| format!("{b:02x}")).collect();
    format!("{VERSION}:{kind}:{}", &hex[..10])
}
