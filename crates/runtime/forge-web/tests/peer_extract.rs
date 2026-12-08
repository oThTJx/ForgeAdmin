//! PeerAddr extractor reads the socket address from RequestParts (adapter-filled).

use forge_web::{
    request_env, FromRequestParts, HandlerFn, Json, Method, PeerAddr, RequestParts, Router,
};
use forge_web_axum::execute_request;
use http::Uri;
use std::net::SocketAddr;

#[tokio::test]
async fn peer_addr_extractor_reads_parts_peer() {
    let addr: SocketAddr = "203.0.113.9:443".parse().unwrap();
    let container = forge_kernel::di::ContainerBuilder::new().build().unwrap();
    let router = Router::new().get(
        "/peer",
        HandlerFn::new(move |peer: PeerAddr| async move {
            assert_eq!(peer.0, Some(addr));
            Json(serde_json::json!({ "ok": true }))
        }),
    );

    let parts = RequestParts {
        method: Method::GET,
        uri: "/peer".parse::<Uri>().unwrap(),
        headers: Default::default(),
        path_params: Default::default(),
        peer: Some(addr),
    };
    let env = request_env(container.clone(), parts, bytes::Bytes::new()).unwrap();
    let resp = execute_request(&container, &router, env).await;
    assert_eq!(resp.status, http::StatusCode::OK);
}

#[tokio::test]
async fn peer_addr_extractor_allows_missing_peer() {
    let container = forge_kernel::di::ContainerBuilder::new().build().unwrap();
    let router = Router::new().get(
        "/peer",
        HandlerFn::new(|peer: PeerAddr| async move {
            assert!(peer.0.is_none());
            Json(serde_json::json!({ "ok": true }))
        }),
    );

    let parts = RequestParts {
        method: Method::GET,
        uri: "/peer".parse::<Uri>().unwrap(),
        headers: Default::default(),
        path_params: Default::default(),
        peer: None,
    };
    let env = request_env(container.clone(), parts, bytes::Bytes::new()).unwrap();
    let resp = execute_request(&container, &router, env).await;
    assert_eq!(resp.status, http::StatusCode::OK);
}

#[tokio::test]
async fn from_parts_returns_socket() {
    let addr: SocketAddr = "198.51.100.7:8443".parse().unwrap();
    let env = request_env(
        forge_kernel::di::ContainerBuilder::new().build().unwrap(),
        RequestParts {
            method: Method::GET,
            uri: "/".parse().unwrap(),
            headers: Default::default(),
            path_params: Default::default(),
            peer: Some(addr),
        },
        bytes::Bytes::new(),
    )
    .unwrap();
    let PeerAddr(peer) = PeerAddr::from_parts(&env).await.unwrap();
    assert_eq!(peer, Some(addr));
}
