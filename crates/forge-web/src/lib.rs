//! HTTP-agnostic Web Runtime (ADR-005). No Axum types in the public API.

mod error;
mod extract;
mod handler;
mod inject;
mod request;
mod response;
mod router;
mod contribution;
mod server;

pub use contribution::WebContribution;
pub use server::{execute_request, request_env};
pub use error::{WebError, WebResult};
pub use extract::{FromRequest, FromRequestParts, Json, Path, Query};
pub use handler::{ErasedHandler, HandlerFn, HandlerFnBody};
pub use inject::Inject;
pub use request::{Method, RequestParts, WebRequest};
pub use response::{IntoResponse, ResponseBody, WebResponse};
pub use router::{Route, Router};

use forge_context::RequestContext;
use forge_core::Identity;
use forge_di::{Container, Scope};

/// Per-request bag: parts + body + DI scope + identity context.
pub struct RequestEnv {
    pub parts: RequestParts,
    pub body: bytes::Bytes,
    pub scope: Scope,
    pub container: Container,
    pub request_ctx: RequestContext,
}

impl RequestEnv {
    pub fn new(parts: RequestParts, body: bytes::Bytes, container: Container, scope: Scope) -> Self {
        Self {
            parts,
            body,
            scope,
            container,
            request_ctx: RequestContext::new(None),
        }
    }

    pub fn set_identity(&mut self, identity: Identity) {
        self.request_ctx.identity = Some(identity);
    }
}
