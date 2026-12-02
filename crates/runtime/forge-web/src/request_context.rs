//! Per-request HTTP context including W3C [`TraceContext`].

use forge_contracts::obs::TraceContext;
use http::HeaderMap;
use std::collections::BTreeMap;

/// Values derived once per inbound HTTP request (distinct from kernel `RequestContext`).
#[derive(Debug, Clone)]
pub struct HttpRequestContext {
    pub request_id: Option<String>,
    pub trace: TraceContext,
}

impl HttpRequestContext {
    pub fn from_headers(headers: &HeaderMap) -> Self {
        let request_id = headers
            .get("x-request-id")
            .and_then(|v| v.to_str().ok())
            .map(|s| s.to_string());
        let pairs: Vec<(String, String)> = headers
            .iter()
            .filter_map(|(k, v)| {
                let value = v.to_str().ok()?.to_string();
                Some((k.as_str().to_string(), value))
            })
            .collect();
        let trace = TraceContext::from_headers(pairs.iter().map(|(k, v)| (k.as_str(), v.as_str())));
        Self { request_id, trace }
    }

    pub fn inject_outgoing(&self, headers: &mut BTreeMap<String, String>) {
        self.trace.inject_headers(headers);
        if let Some(rid) = &self.request_id {
            headers.insert("x-request-id".into(), rid.clone());
        }
    }
}

/// Alias kept for plan wording (`RequestContext` in HTTP shells).
pub type RequestTraceContext = HttpRequestContext;
