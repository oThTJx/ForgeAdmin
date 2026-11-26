use http::{HeaderMap, Method as HttpMethod, Uri};
use std::collections::HashMap;

pub type Method = HttpMethod;

#[derive(Clone, Debug)]
pub struct RequestParts {
    pub method: Method,
    pub uri: Uri,
    pub headers: HeaderMap,
    /// Path params filled by router match.
    pub path_params: HashMap<String, String>,
}

/// Full request snapshot used by adapters.
#[derive(Clone, Debug)]
pub struct WebRequest {
    pub parts: RequestParts,
    pub body: bytes::Bytes,
}
