//! Transport-neutral WebSocket contracts. Adapters own channel SDKs.

use crate::error::{WebError, WebResult};
use crate::extract::FromRequestParts;
use crate::response::{ResponseBody, WebResponse};
use crate::stream::WebUpgrade;
use crate::RequestEnv;
use bytes::Bytes;
use http::StatusCode;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

pub type WebSocketFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, WebError>> + Send + 'a>>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WebSocketMessage {
    Text(String),
    Binary(Bytes),
    Close,
}

pub trait WebSocketConnection: Send {
    fn recv<'a>(&'a mut self) -> WebSocketFuture<'a, Option<WebSocketMessage>>;
    fn send<'a>(&'a mut self, message: WebSocketMessage) -> WebSocketFuture<'a, ()>;
    fn close<'a>(&'a mut self) -> WebSocketFuture<'a, ()>;
}

pub trait WebSocketHandler: Send + Sync + 'static {
    fn call<'a>(&'a self, socket: Box<dyn WebSocketConnection>) -> WebSocketFuture<'a, ()>;
}

type AcceptFn = Box<dyn FnOnce(Arc<dyn WebSocketHandler>) -> WebUpgrade + Send>;

/// One-shot upgrade ticket extracted from the request.
pub struct WebSocketUpgrade {
    pending: Arc<Mutex<Option<AcceptFn>>>,
}

impl WebSocketUpgrade {
    /// Build an upgrade ticket around a one-shot accept factory (tests / adapters).
    pub fn from_factory<F>(factory: F) -> Self
    where
        F: FnOnce(Arc<dyn WebSocketHandler>) -> WebUpgrade + Send + 'static,
    {
        Self {
            pending: Arc::new(Mutex::new(Some(Box::new(factory)))),
        }
    }

    pub fn accept(self, handler: Arc<dyn WebSocketHandler>) -> WebResponse {
        let factory = {
            let mut guard = self.pending.lock().expect("poison");
            guard.take()
        };
        match factory {
            Some(factory) => {
                let upgrade = factory(handler);
                let mut response = WebResponse::new(StatusCode::SWITCHING_PROTOCOLS);
                response.body = ResponseBody::Upgrade(upgrade);
                response
            }
            None => {
                let mut response = WebResponse::new(StatusCode::BAD_REQUEST);
                let _ = response.headers.insert(
                    http::header::CONTENT_TYPE,
                    http::HeaderValue::from_static("text/plain"),
                );
                response.body =
                    ResponseBody::Bytes(Bytes::from_static(b"upgrade already accepted"));
                response
            }
        }
    }
}

impl Clone for WebSocketUpgrade {
    fn clone(&self) -> Self {
        Self {
            pending: self.pending.clone(),
        }
    }
}

/// Adapter-provided port inserted into request [`crate::Extensions`].
pub trait WebSocketUpgradePort: Send + Sync {
    fn take_upgrade(&self) -> Result<WebSocketUpgrade, WebError>;
}

impl FromRequestParts for WebSocketUpgrade {
    fn from_parts<'a>(
        env: &'a RequestEnv,
    ) -> Pin<Box<dyn Future<Output = WebResult<Self>> + Send + 'a>> {
        Box::pin(async move {
            let port = env
                .extensions
                .get::<Arc<dyn WebSocketUpgradePort>>()
                .cloned()
                .ok_or_else(|| WebError::BadRequest("websocket upgrade not available".into()))?;
            port.take_upgrade()
        })
    }
}
