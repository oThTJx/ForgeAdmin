use bytes::Bytes;
use forge_kernel::di::ContainerBuilder;
use forge_web::{
    FromRequestParts, Method, RequestEnv, RequestParts, ResponseBody, WebError,
    WebSocketConnection, WebSocketFuture, WebSocketHandler, WebSocketMessage, WebSocketUpgrade,
    WebSocketUpgradePort, WebUpgrade,
};
use http::{HeaderMap, StatusCode};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

struct FakeConnection {
    inbox: Vec<WebSocketMessage>,
    outbox: Arc<Mutex<Vec<WebSocketMessage>>>,
}

impl WebSocketConnection for FakeConnection {
    fn recv<'a>(&'a mut self) -> WebSocketFuture<'a, Option<WebSocketMessage>> {
        Box::pin(async move { Ok(self.inbox.pop()) })
    }

    fn send<'a>(&'a mut self, message: WebSocketMessage) -> WebSocketFuture<'a, ()> {
        Box::pin(async move {
            self.outbox.lock().expect("poison").push(message);
            Ok(())
        })
    }

    fn close<'a>(&'a mut self) -> WebSocketFuture<'a, ()> {
        Box::pin(async move {
            self.outbox
                .lock()
                .expect("poison")
                .push(WebSocketMessage::Close);
            Ok(())
        })
    }
}

struct EchoHandler;

impl WebSocketHandler for EchoHandler {
    fn call<'a>(&'a self, mut socket: Box<dyn WebSocketConnection>) -> WebSocketFuture<'a, ()> {
        Box::pin(async move {
            while let Some(msg) = socket.recv().await? {
                match msg {
                    WebSocketMessage::Close => break,
                    other => socket.send(other).await?,
                }
            }
            socket.close().await
        })
    }
}

struct AcceptedUpgrade {
    handler: Arc<dyn WebSocketHandler>,
    socket: Box<dyn WebSocketConnection>,
}

struct FakeUpgradePort {
    ticket: WebSocketUpgrade,
}

impl FakeUpgradePort {
    fn new(outbox: Arc<Mutex<Vec<WebSocketMessage>>>) -> Self {
        let ticket = WebSocketUpgrade::from_factory(move |handler| {
            let conn = FakeConnection {
                inbox: vec![
                    WebSocketMessage::Text("hi".into()),
                    WebSocketMessage::Binary(Bytes::from_static(b"bin")),
                    WebSocketMessage::Close,
                ]
                .into_iter()
                .rev()
                .collect(),
                outbox,
            };
            WebUpgrade::new(AcceptedUpgrade {
                handler,
                socket: Box::new(conn),
            })
        });
        Self { ticket }
    }
}

impl WebSocketUpgradePort for FakeUpgradePort {
    fn take_upgrade(&self) -> Result<WebSocketUpgrade, WebError> {
        // Each extraction clones the same one-shot pending cell.
        Ok(self.ticket.clone())
    }
}

fn env_with_port(port: Arc<dyn WebSocketUpgradePort>) -> RequestEnv {
    let container = ContainerBuilder::new().build().unwrap();
    let scope = container.create_scope().unwrap();
    let mut env = RequestEnv::new(
        RequestParts {
            method: Method::GET,
            uri: "/ws".parse().unwrap(),
            headers: HeaderMap::new(),
            path_params: HashMap::new(),
            peer: None,
        },
        Bytes::new(),
        container.clone(),
        scope,
    );
    env.extensions.insert(port);
    env
}

#[tokio::test]
async fn accept_forwards_text_and_binary_once() {
    let outbox = Arc::new(Mutex::new(Vec::new()));
    let port: Arc<dyn WebSocketUpgradePort> = Arc::new(FakeUpgradePort::new(outbox.clone()));
    let env = env_with_port(port);
    let upgrade = WebSocketUpgrade::from_parts(&env).await.unwrap();
    let response = upgrade.accept(Arc::new(EchoHandler));
    assert!(matches!(response.body, ResponseBody::Upgrade(_)));
    let ResponseBody::Upgrade(body) = response.body else {
        unreachable!();
    };
    let accepted = body.into_inner::<AcceptedUpgrade>().expect("accepted");
    accepted
        .handler
        .call(accepted.socket)
        .await
        .expect("handler");
    let sent = outbox.lock().unwrap().clone();
    assert_eq!(
        sent,
        vec![
            WebSocketMessage::Text("hi".into()),
            WebSocketMessage::Binary(Bytes::from_static(b"bin")),
            WebSocketMessage::Close,
        ]
    );
}

#[tokio::test]
async fn duplicate_accept_returns_bad_request() {
    let outbox = Arc::new(Mutex::new(Vec::new()));
    let port: Arc<dyn WebSocketUpgradePort> = Arc::new(FakeUpgradePort::new(outbox));
    let env = env_with_port(port);
    let first = WebSocketUpgrade::from_parts(&env).await.unwrap();
    let second = WebSocketUpgrade::from_parts(&env).await.unwrap();
    let ok = first.accept(Arc::new(EchoHandler));
    assert!(matches!(ok.body, ResponseBody::Upgrade(_)));
    let dup = second.accept(Arc::new(EchoHandler));
    assert_eq!(dup.status, StatusCode::BAD_REQUEST);
}
