//! Axum ↔ forge-web bridge. Business handlers must use `forge-web` extractors only.

use axum::body::Body;
use axum::extract::{Request, State};
use axum::response::{IntoResponse, Response};
use forge_di::Container;
use forge_web::{
    execute_request, request_env, RequestParts, ResponseBody, Router, WebResponse,
};

#[derive(Clone)]
pub struct ForgeAxumState {
    pub container: Container,
    pub router: Router,
}

pub async fn forge_axum_handler(
    State(state): State<ForgeAxumState>,
    req: Request,
) -> Response {
    match dispatch(state, req).await {
        Ok(resp) => resp,
        Err(e) => (http::StatusCode::INTERNAL_SERVER_ERROR, e).into_response(),
    }
}

async fn dispatch(state: ForgeAxumState, req: Request) -> Result<Response, String> {
    let (parts, body) = req.into_parts();
    let bytes = axum::body::to_bytes(body, 2 * 1024 * 1024)
        .await
        .map_err(|e| e.to_string())?;

    let forge_parts = RequestParts {
        method: parts.method,
        uri: parts.uri,
        headers: parts.headers,
        path_params: Default::default(),
    };

    let env =
        request_env(state.container.clone(), forge_parts, bytes).map_err(|e| e.to_string())?;
    let web_resp = execute_request(&state.container, &state.router, env).await;
    Ok(to_axum_response(web_resp))
}

fn to_axum_response(resp: WebResponse) -> Response {
    let body = match resp.body {
        ResponseBody::Empty => Body::empty(),
        ResponseBody::Bytes(b) => Body::from(b),
    };
    let mut builder = Response::builder().status(resp.status);
    for (k, v) in resp.headers.iter() {
        builder = builder.header(k, v);
    }
    builder.body(body).unwrap_or_else(|_| {
        Response::builder()
            .status(http::StatusCode::INTERNAL_SERVER_ERROR)
            .body(Body::empty())
            .expect("empty body")
    })
}
