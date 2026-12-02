//! Server-Sent Events encoding helpers.

use crate::error::WebError;
use crate::stream::ByteStream;
use bytes::{Bytes, BytesMut};
use futures_util::StreamExt;
use std::pin::Pin;
use std::time::Duration;

/// One SSE event before framing.
#[derive(Debug, Clone)]
pub struct SseEvent {
    pub id: Option<String>,
    pub event: Option<String>,
    pub data: Bytes,
    pub retry: Option<Duration>,
}

impl SseEvent {
    /// Encode as SSE wire format (`id` / `event` / `retry` / multiline `data` + blank line).
    pub fn encode(&self) -> Bytes {
        let mut buf = BytesMut::new();
        if let Some(id) = &self.id {
            buf.extend_from_slice(b"id: ");
            buf.extend_from_slice(id.as_bytes());
            buf.extend_from_slice(b"\n");
        }
        if let Some(event) = &self.event {
            buf.extend_from_slice(b"event: ");
            buf.extend_from_slice(event.as_bytes());
            buf.extend_from_slice(b"\n");
        }
        if let Some(retry) = self.retry {
            let ms = retry.as_millis();
            buf.extend_from_slice(b"retry: ");
            buf.extend_from_slice(ms.to_string().as_bytes());
            buf.extend_from_slice(b"\n");
        }
        if self.data.is_empty() {
            buf.extend_from_slice(b"data: \n");
        } else {
            for line in self.data.split(|&b| b == b'\n') {
                buf.extend_from_slice(b"data: ");
                buf.extend_from_slice(line);
                buf.extend_from_slice(b"\n");
            }
        }
        buf.extend_from_slice(b"\n");
        buf.freeze()
    }
}

/// Map an SSE event stream into a framed [`ByteStream`].
pub fn encode_sse_stream(
    events: Pin<Box<dyn futures_util::Stream<Item = Result<SseEvent, WebError>> + Send + 'static>>,
) -> ByteStream {
    Box::pin(events.map(|item| item.map(|event| event.encode())))
}
