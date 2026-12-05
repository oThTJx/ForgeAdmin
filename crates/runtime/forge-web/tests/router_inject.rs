use forge_kernel::di::ContainerBuilder;
use forge_web::{
    execute_request, request_env, HandlerFn, Inject, Json, Method, Path, RequestParts, Router,
};
use http::Uri;
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

#[derive(Default)]
struct Counter {
    n: AtomicUsize,
}

#[derive(Serialize, Deserialize)]
struct CounterView {
    n: usize,
}

async fn get_counter(Inject(counter): Inject<Counter>) -> Json<CounterView> {
    Json(CounterView {
        n: counter.n.load(Ordering::SeqCst),
    })
}

async fn bump(Inject(counter): Inject<Counter>) -> Json<CounterView> {
    let n = counter.n.fetch_add(1, Ordering::SeqCst) + 1;
    Json(CounterView { n })
}

async fn echo_id(Path(id): Path<i64>) -> Json<serde_json::Value> {
    Json(serde_json::json!({ "id": id }))
}

#[tokio::test]
async fn inject_singleton_across_requests() {
    let mut b = ContainerBuilder::new();
    b.singleton::<Counter>(|| Ok(Counter::default())).unwrap();
    let container = b.build().unwrap();

    let router = Router::new()
        .get("/counter", HandlerFn::new(get_counter))
        .post("/counter/bump", HandlerFn::new(bump));

    for _ in 0..3 {
        let parts = RequestParts {
            method: Method::POST,
            uri: "/counter/bump".parse::<Uri>().unwrap(),
            headers: Default::default(),
            path_params: Default::default(),
            peer: None,
        };
        let env = request_env(container.clone(), parts, bytes::Bytes::new()).unwrap();
        let resp = execute_request(&container, &router, env).await;
        assert_eq!(resp.status, http::StatusCode::OK);
    }

    let parts = RequestParts {
        method: Method::GET,
        uri: "/counter".parse().unwrap(),
        headers: Default::default(),
        path_params: Default::default(),
        peer: None,
    };
    let env = request_env(container.clone(), parts, bytes::Bytes::new()).unwrap();
    let resp = execute_request(&container, &router, env).await;
    let body_bytes = match resp.body {
        forge_web::ResponseBody::Bytes(b) => b,
        _ => panic!("expected body"),
    };
    let view: CounterView = serde_json::from_slice(&body_bytes).unwrap();
    assert_eq!(view.n, 3);
}

#[tokio::test]
async fn path_param_extract() {
    let container = ContainerBuilder::new().build().unwrap();
    let router = Router::new().get("/users/{id}", HandlerFn::new(echo_id));
    let parts = RequestParts {
        method: Method::GET,
        uri: "/users/42".parse().unwrap(),
        headers: Default::default(),
        path_params: Default::default(),
        peer: None,
    };
    let env = request_env(container.clone(), parts, bytes::Bytes::new()).unwrap();
    let resp = execute_request(&container, &router, env).await;
    let body = match resp.body {
        forge_web::ResponseBody::Bytes(b) => b,
        _ => panic!("body"),
    };
    let v: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(v["id"], 42);
}

#[tokio::test]
async fn scoped_isolated_per_request() {
    #[derive(Default)]
    struct ReqToken {
        id: AtomicUsize,
    }
    static NEXT: AtomicUsize = AtomicUsize::new(1);

    let mut b = ContainerBuilder::new();
    b.scoped::<ReqToken>(|| {
        Ok(ReqToken {
            id: AtomicUsize::new(NEXT.fetch_add(1, Ordering::SeqCst)),
        })
    })
    .unwrap();
    let container = b.build().unwrap();

    async fn read(Inject(t): Inject<ReqToken>) -> Json<serde_json::Value> {
        Json(serde_json::json!({ "id": t.id.load(Ordering::SeqCst) }))
    }
    let router = Router::new().get("/t", HandlerFn::new(read));

    let mut ids = Vec::new();
    for _ in 0..2 {
        let parts = RequestParts {
            method: Method::GET,
            uri: "/t".parse().unwrap(),
            headers: Default::default(),
            path_params: Default::default(),
            peer: None,
        };
        let env = request_env(container.clone(), parts, bytes::Bytes::new()).unwrap();
        let resp = execute_request(&container, &router, env).await;
        let body = match resp.body {
            forge_web::ResponseBody::Bytes(b) => b,
            _ => panic!("body"),
        };
        let v: serde_json::Value = serde_json::from_slice(&body).unwrap();
        ids.push(v["id"].as_u64().unwrap());
    }
    assert_ne!(ids[0], ids[1]);
    let _ = Arc::new(());
}
