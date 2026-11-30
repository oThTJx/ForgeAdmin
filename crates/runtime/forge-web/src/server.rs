use crate::response::WebResponse;
use crate::router::Router;
use crate::RequestEnv;
use forge_kernel::di::Container;

/// Run one request against a router with a fresh request scope.
pub async fn execute_request(
    _container: &Container,
    router: &Router,
    mut env: RequestEnv,
) -> WebResponse {
    let response = router.dispatch(&mut env).await;
    // Ordinary responses finish before scope close (ADR-005 V1).
    env.scope.close();
    response
}

pub fn request_env(
    container: Container,
    parts: crate::request::RequestParts,
    body: bytes::Bytes,
) -> Result<RequestEnv, forge_kernel::di::DiError> {
    let scope = container.create_scope()?;
    Ok(RequestEnv::new(parts, body, container, scope))
}
