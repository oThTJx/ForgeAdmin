use crate::handler::ErasedHandler;
use crate::response::WebResponse;
use crate::router::{Route, Router};
use crate::RequestEnv;
use forge_kernel::di::Container;
use std::sync::Arc;

/// Run one request against a router with a fresh request scope.
pub async fn execute_request(
    _container: &Container,
    router: &Router,
    mut env: RequestEnv,
) -> WebResponse {
    router.dispatch(&mut env).await
}

pub async fn execute_matched_request(
    router: &Router,
    route: &Route,
    env: &mut RequestEnv,
) -> WebResponse {
    router.dispatch_matched(route, env).await
}

pub async fn execute_handler_request(
    router: &Router,
    handler: Arc<dyn ErasedHandler>,
    env: &mut RequestEnv,
    pattern: &str,
) -> WebResponse {
    router.dispatch_handler(handler, env, pattern).await
}

pub fn request_env(
    container: Container,
    parts: crate::request::RequestParts,
    body: bytes::Bytes,
) -> Result<RequestEnv, forge_kernel::di::DiError> {
    if container.is_shut_down() {
        return Err(forge_kernel::di::DiError::ShutDown);
    }
    Ok(RequestEnv::new(parts, body, container))
}
