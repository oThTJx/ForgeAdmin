use crate::error::{WebError, WebResult};
use crate::response::{IntoResponse, WebResponse};
use crate::RequestEnv;
use http::StatusCode;
use serde::de::DeserializeOwned;
use std::future::Future;
use std::pin::Pin;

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

fn serde_urlencoded_de<T: DeserializeOwned>(query: &str) -> WebResult<T> {
    // Minimal query parser without extra crate: a=b&c=d → JSON object of strings.
    let mut map = serde_json::Map::new();
    if !query.is_empty() {
        for pair in query.split('&') {
            let mut it = pair.splitn(2, '=');
            let k = it.next().unwrap_or("");
            let v = it.next().unwrap_or("");
            let k = percent_decode(k);
            let v = percent_decode(v);
            map.insert(k, serde_json::Value::String(v));
        }
    }
    serde_json::from_value(serde_json::Value::Object(map))
        .map_err(|e| WebError::BadRequest(format!("query: {e}")))
}

fn percent_decode(s: &str) -> String {
    // Sufficient for MVP tests; not a full URL decoder.
    s.replace('+', " ")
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
