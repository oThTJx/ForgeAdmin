//! W8-2b end-to-end: the host transport really posts the signed payload, and a
//! non-2xx response leaves the delivery retryable.

use std::time::Duration;

use forge_admin_server::wiring::webhook::{
    signature_header_value, HttpWebhookTransport, SIGNATURE_HEADER,
};
use forge_events::webhook::{
    DeliveryState, WebhookDelivery, WebhookQueue, WebhookStore, WebhookWorker,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

struct Received {
    signature: String,
    body: String,
}

/// Minimal HTTP/1.1 stub: reads one request, answers `status`, reports headers.
async fn serve_once(
    status: &'static str,
) -> (String, tokio::task::JoinHandle<Received>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/hook", listener.local_addr().unwrap());
    let handle = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut buffer = Vec::new();
        let mut chunk = [0u8; 1024];
        let header_end = loop {
            let read = socket.read(&mut chunk).await.unwrap();
            assert!(read > 0, "request closed early");
            buffer.extend_from_slice(&chunk[..read]);
            if let Some(position) = buffer.windows(4).position(|w| w == b"\r\n\r\n") {
                break position + 4;
            }
        };
        let head = String::from_utf8_lossy(&buffer[..header_end]).to_string();
        let signature = head
            .lines()
            .find_map(|line| {
                let (name, value) = line.split_once(':')?;
                (name.eq_ignore_ascii_case(SIGNATURE_HEADER)).then(|| value.trim().to_string())
            })
            .unwrap_or_default();
        let content_length = head
            .lines()
            .find_map(|line| {
                let (name, value) = line.split_once(':')?;
                name.eq_ignore_ascii_case("content-length")
                    .then(|| value.trim().parse::<usize>().ok())
                    .flatten()
            })
            .unwrap_or(0);
        while buffer.len() < header_end + content_length {
            let read = socket.read(&mut chunk).await.unwrap();
            assert!(read > 0, "body closed early");
            buffer.extend_from_slice(&chunk[..read]);
        }
        let body = String::from_utf8_lossy(&buffer[header_end..header_end + content_length])
            .to_string();
        socket
            .write_all(format!("HTTP/1.1 {status}\r\ncontent-length: 0\r\n\r\n").as_bytes())
            .await
            .unwrap();
        socket.flush().await.unwrap();
        Received { signature, body }
    });
    (url, handle)
}

fn delivery(id: &str, endpoint: &str, payload: &str) -> WebhookDelivery {
    WebhookDelivery {
        id: id.into(),
        endpoint: endpoint.into(),
        payload: payload.into(),
        attempts: 0,
        next_attempt_unix: 0,
        state: DeliveryState::Pending,
    }
}

#[tokio::test]
async fn delivery_posts_the_signed_payload() {
    let (endpoint, server) = serve_once("200 OK").await;
    let mut store = WebhookStore::default();
    let payload = r#"{"event":"tenant.created","id":"t1"}"#;
    assert!(store.enqueue(delivery("evt-1", &endpoint, payload)));
    let worker = WebhookWorker::new(b"top-secret".to_vec(), 3, 10);
    let transport = HttpWebhookTransport::new(Duration::from_secs(5));

    let report = worker.run_once(&mut store, &transport, 100).await.unwrap();
    assert_eq!(report.delivered, 1);
    assert_eq!(report.retried, 0);

    let received = server.await.unwrap();
    assert_eq!(received.body, payload);
    assert_eq!(
        received.signature,
        signature_header_value(&worker.signature(payload))
    );
    // Delivered means the queue row is gone.
    assert!(store.due(100, 10).await.unwrap().is_empty());
}

#[tokio::test]
async fn a_non_2xx_response_stays_retryable() {
    let (endpoint, server) = serve_once("500 Internal Server Error").await;
    let mut store = WebhookStore::default();
    assert!(store.enqueue(delivery("evt-2", &endpoint, "{}")));
    let worker = WebhookWorker::new(b"secret".to_vec(), 3, 10);
    let transport = HttpWebhookTransport::new(Duration::from_secs(5));

    let report = worker.run_once(&mut store, &transport, 100).await.unwrap();
    assert_eq!(report.delivered, 0);
    assert_eq!(report.retried, 1);
    let _ = server.await.unwrap();
    // Backoff pushes the next attempt into the future; it stays queued.
    let later = store.due(100 + 60, 10).await.unwrap();
    assert_eq!(later.len(), 1);
    assert!(later[0].attempts >= 1);
    assert_eq!(later[0].state, DeliveryState::Pending);
}
