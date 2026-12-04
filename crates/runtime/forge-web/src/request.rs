use http::{HeaderMap, Method as HttpMethod, Uri};
use std::collections::HashMap;
use std::net::SocketAddr;

pub type Method = HttpMethod;

#[derive(Clone, Debug)]
pub struct RequestParts {
    pub method: Method,
    pub uri: Uri,
    pub headers: HeaderMap,
    /// Path params filled by router match.
    pub path_params: HashMap<String, String>,
    /// Trusted socket peer from the HTTP adapter (`ConnectInfo`). Never from
    /// forwarded headers.
    pub peer: Option<SocketAddr>,
}

/// Full request snapshot used by adapters.
#[derive(Clone, Debug)]
pub struct WebRequest {
    pub parts: RequestParts,
    pub body: bytes::Bytes,
}
