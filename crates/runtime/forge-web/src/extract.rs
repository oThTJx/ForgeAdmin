use crate::error::{WebError, WebResult};
use crate::response::{IntoResponse, WebResponse};
use crate::RequestEnv;
use http::StatusCode;
use serde::de::DeserializeOwned;
use std::future::Future;
use std::net::SocketAddr;
use std::pin::Pin;

/// Trusted socket peer from [`crate::RequestParts::peer`] (adapter-filled).
///
/// Forwarded headers are never consulted — lockout and similar controls must
/// use this extractor (or `parts.peer`) only.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PeerAddr(pub Option<SocketAddr>);

impl FromRequestParts for PeerAddr {
    fn from_parts<'a>(
        env: &'a RequestEnv,
    ) -> Pin<Box<dyn Future<Output = WebResult<Self>> + Send + 'a>> {
        Box::pin(async move { Ok(PeerAddr(env.parts.peer)) })
    }
}

pub trait FromRequestParts: Sized {
    fn from_parts<'a>(
        env: &'a RequestEnv,
    ) -> Pin<Box<dyn Future<Output = WebResult<Self>> + Send + 'a>>;
}

pub trait FromRequest: Sized {
    fn from_request<'a>(
        env: &'a mut RequestEnv,
    ) -> Pin<Box<dyn Future<Output = WebResult<Self>> + Send + 'a>>;
}

pub struct Path<T>(pub T);

impl<T: DeserializeOwned + Send + 'static> FromRequestParts for Path<T> {
    fn from_parts<'a>(
        env: &'a RequestEnv,
    ) -> Pin<Box<dyn Future<Output = WebResult<Self>> + Send + 'a>> {
        Box::pin(async move {
            let map = &env.parts.path_params;
            // Single param: deserialize from the only value or from JSON object of params.
            if map.len() == 1 {
                let v = map.values().next().unwrap();
                // Try direct for string/number wrappers via JSON string
                if let Ok(parsed) =
                    serde_json::from_value::<T>(serde_json::Value::String(v.clone()))
                {
                    return Ok(Path(parsed));
                }
                if let Ok(n) = v.parse::<i64>() {
                    if let Ok(parsed) = serde_json::from_value::<T>(serde_json::json!(n)) {
                        return Ok(Path(parsed));
                    }
                }
            }
            let obj = serde_json::Value::Object(
                map.iter()
                    .map(|(k, v)| (k.clone(), serde_json::Value::String(v.clone())))
                    .collect(),
            );
            let parsed = serde_json::from_value(obj)
                .map_err(|e| WebError::BadRequest(format!("path: {e}")))?;
            Ok(Path(parsed))
        })
    }
}

pub struct Query<T>(pub T);
impl<T: DeserializeOwned + Send + 'static> FromRequestParts for Query<T> {
    fn from_parts<'a>(
        env: &'a RequestEnv,
    ) -> Pin<Box<dyn Future<Output = WebResult<Self>> + Send + 'a>> {
        Box::pin(async move {
            let query = env.parts.uri.query().unwrap_or("");
            let parsed: T = serde_urlencoded_de(query)?;
            Ok(Query(parsed))
        })
    }
}

/// Request headers as an extractor (e.g. `If-Match`).
#[derive(Clone)]
pub struct Headers(pub http::HeaderMap);

impl FromRequestParts for Headers {
    fn from_parts<'a>(
        env: &'a RequestEnv,
    ) -> Pin<Box<dyn Future<Output = WebResult<Self>> + Send + 'a>> {
        Box::pin(async move { Ok(Headers(env.parts.headers.clone())) })
    }
}

fn serde_urlencoded_de<T: DeserializeOwned>(query: &str) -> WebResult<T> {
    // Minimal query parser without extra crate: a=b&c=d → JSON object of strings,
    // with numeric/bool coercion so `?limit=20` works for typed structs.
    let mut map = serde_json::Map::new();
    if !query.is_empty() {
        for pair in query.split('&') {
            let mut it = pair.splitn(2, '=');
            let k = it.next().unwrap_or("");
            let v = it.next().unwrap_or("");
            let k = percent_decode(k);
            let v = percent_decode(v);
            map.insert(k, coerce_query_json(&v));
        }
    }
    let obj = serde_json::Value::Object(map);
    match serde_json::from_value::<T>(obj.clone()) {
        Ok(parsed) => Ok(parsed),
        Err(_) => {
            // Fallback: all strings (e.g. `BTreeMap<String, String>` list filters).
            let as_strings = match obj {
                serde_json::Value::Object(m) => serde_json::Value::Object(
                    m.into_iter()
                        .map(|(k, v)| {
                            let s = match v {
                                serde_json::Value::String(s) => s,
                                other => other.to_string().trim_matches('"').to_string(),
                            };
                            (k, serde_json::Value::String(s))
                        })
                        .collect(),
                ),
                other => other,
            };
            serde_json::from_value(as_strings)
                .map_err(|e| WebError::BadRequest(format!("query: {e}")))
        }
    }
}

fn coerce_query_json(s: &str) -> serde_json::Value {
    if s == "true" {
        return serde_json::Value::Bool(true);
    }
    if s == "false" {
        return serde_json::Value::Bool(false);
    }
    if let Ok(n) = s.parse::<u64>() {
        return serde_json::json!(n);
    }
    if let Ok(n) = s.parse::<i64>() {
        return serde_json::json!(n);
    }
    serde_json::Value::String(s.to_string())
}

/// Percent-decode form/query bytes, then UTF-8 decode (CJK-safe).
pub fn percent_decode(s: &str) -> String {
    // Decode %XX and application/x-www-form-urlencoded '+' into raw bytes first;
    // pushing Latin-1 chars one-by-one breaks multi-byte UTF-8 (e.g. 订单).
    let mut out = Vec::with_capacity(s.len());
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                let h = (bytes[i + 1] as char).to_digit(16);
                let l = (bytes[i + 2] as char).to_digit(16);
                if let (Some(h), Some(l)) = (h, l) {
                    out.push((h * 16 + l) as u8);
                    i += 3;
                } else {
                    out.push(b'%');
                    i += 1;
                }
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub struct Json<T>(pub T);

impl<T: DeserializeOwned + Send + 'static> FromRequest for Json<T> {
    fn from_request<'a>(
        env: &'a mut RequestEnv,
    ) -> Pin<Box<dyn Future<Output = WebResult<Self>> + Send + 'a>> {
        Box::pin(async move {
            let parsed = serde_json::from_slice(&env.body)
                .map_err(|e| WebError::BadRequest(format!("json: {e}")))?;
            Ok(Json(parsed))
        })
    }
}

impl<T: serde::Serialize> IntoResponse for Json<T> {
    fn into_response(self) -> WebResponse {
        WebResponse::json(StatusCode::OK, &self.0).unwrap_or_else(|e| WebResponse::from_error(&e))
    }
}
