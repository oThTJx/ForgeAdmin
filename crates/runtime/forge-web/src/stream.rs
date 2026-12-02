//! Transport-neutral byte streams for SSE and other chunked responses.

use crate::error::WebError;
use bytes::Bytes;
use futures_util::Stream;
use std::any::Any;
use std::pin::Pin;

/// Object-safe byte stream used by [`crate::ResponseBody::Stream`].
pub type ByteStream = Pin<Box<dyn Stream<Item = Result<Bytes, WebError>> + Send + 'static>>;

/// Opaque upgrade payload owned by the adapter (Task 2+ fills WebSocket details).
pub struct WebUpgrade {
    inner: Box<dyn Any + Send>,
}

impl WebUpgrade {
    pub fn opaque<T: Send + 'static>(value: T) -> Self {
        Self {
            inner: Box::new(value),
        }
    }

    pub fn new<T: Send + 'static>(value: T) -> Self {
        Self::opaque(value)
    }

    pub fn into_inner<T: Send + 'static>(self) -> Option<T> {
        self.inner.downcast().ok().map(|b| *b)
    }
}

impl std::fmt::Debug for WebUpgrade {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("WebUpgrade(..)")
    }
}
