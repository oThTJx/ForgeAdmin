//! `AiGateway` trait — the only business-facing model execution surface.

use std::future::Future;
use std::pin::Pin;

use futures_util::Stream;
use serde_json::Value;

use crate::types::{
    AiError, CallContext, InvocationOutcome, MediaJobHandle, MediaJobState, ModelInvocation,
    RealtimeInvocation, StreamEvent,
};

pub type AiFuture<'a> =
    Pin<Box<dyn Future<Output = Result<InvocationOutcome, AiError>> + Send + 'a>>;

pub type ModelStream = Pin<Box<dyn Stream<Item = Result<StreamEvent, AiError>> + Send>>;

pub type AiStreamFuture<'a> =
    Pin<Box<dyn Future<Output = Result<ModelStream, AiError>> + Send + 'a>>;

#[derive(Debug, Clone, PartialEq)]
pub enum RealtimeClientEvent {
    Text { text: String },
    Audio { pcm16: Vec<u8> },
    ToolResult { call_id: String, output: Value },
    Cancel,
}

#[derive(Debug, Clone, PartialEq)]
pub enum RealtimeServerEvent {
    SessionReady {
        session_id: String,
    },
    TextDelta {
        text: String,
    },
    AudioDelta {
        pcm16: Vec<u8>,
    },
    ToolCall {
        call_id: String,
        name: String,
        arguments: Value,
    },
    Error {
        code: String,
        message: String,
    },
    Closed,
}

/// Opaque realtime session handle. Concrete adapters own the transport.
pub trait RealtimeSession: Send {
    fn send<'a>(
        &'a mut self,
        event: RealtimeClientEvent,
    ) -> Pin<Box<dyn Future<Output = Result<(), AiError>> + Send + 'a>>;

    fn recv<'a>(
        &'a mut self,
    ) -> Pin<Box<dyn Future<Output = Result<RealtimeServerEvent, AiError>> + Send + 'a>>;

    fn close<'a>(&'a mut self) -> Pin<Box<dyn Future<Output = Result<(), AiError>> + Send + 'a>>;
}

pub type BoxedRealtimeSession = Box<dyn RealtimeSession>;

pub type RealtimeFuture<'a> =
    Pin<Box<dyn Future<Output = Result<BoxedRealtimeSession, AiError>> + Send + 'a>>;

pub type MediaJobFuture<'a> =
    Pin<Box<dyn Future<Output = Result<MediaJobState, AiError>> + Send + 'a>>;

/// Unified model gateway. Business modules call this — never provider SDKs.
pub trait AiGateway: Send + Sync {
    fn invoke<'a>(&'a self, ctx: CallContext, invocation: ModelInvocation) -> AiFuture<'a>;

    fn stream<'a>(&'a self, ctx: CallContext, invocation: ModelInvocation) -> AiStreamFuture<'a>;

    fn open_realtime<'a>(
        &'a self,
        ctx: CallContext,
        invocation: RealtimeInvocation,
    ) -> RealtimeFuture<'a>;

    fn poll_media<'a>(&'a self, ctx: CallContext, handle: MediaJobHandle) -> MediaJobFuture<'a>;
}
