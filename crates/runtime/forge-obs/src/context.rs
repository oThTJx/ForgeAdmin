//! Re-export and helpers around [`TraceContext`].

pub use forge_contracts::obs::TraceContext;

use std::collections::BTreeMap;

/// Extract a [`TraceContext`] from a header map (case-insensitive keys).
pub fn from_header_map(headers: &BTreeMap<String, String>) -> TraceContext {
    TraceContext::from_headers(headers.iter().map(|(k, v)| (k.as_str(), v.as_str())))
}
