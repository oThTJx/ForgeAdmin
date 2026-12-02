use bytes::Bytes;
use forge_web::{ResponseBody, SseEvent, WebError, WebResponse};
use futures_util::stream::{self, StreamExt};
use http::header;
use std::pin::Pin;
use std::time::Duration;

#[tokio::test]
async fn sse_framing_multiline_id_and_retry() {
    let events = stream::iter(vec![
        Ok(SseEvent {
            id: Some("1".into()),
            event: Some("note".into()),
            data: Bytes::from_static(b"hello\nworld"),
            retry: Some(Duration::from_millis(1500)),
        }),
        Ok(SseEvent {
            id: None,
            event: None,
            data: Bytes::from_static(b"plain"),
            retry: None,
        }),
    ]);
    let response = WebResponse::sse(Box::pin(events));
    assert_eq!(
        response.headers.get(header::CONTENT_TYPE).unwrap(),
        "text/event-stream"
    );
    assert_eq!(
        response.headers.get(header::CACHE_CONTROL).unwrap(),
        "no-store"
    );
    assert_eq!(
        response.headers.get("x-accel-buffering").unwrap(),
        "no"
    );
    assert!(!response.body.is_replayable());

    let ResponseBody::Stream(mut body) = response.body else {
        panic!("expected stream body");
    };
    let first = body.next().await.unwrap().unwrap();
    let text = String::from_utf8(first.to_vec()).unwrap();
    assert!(text.contains("id: 1\n"));
    assert!(text.contains("event: note\n"));
    assert!(text.contains("retry: 1500\n"));
    assert!(text.contains("data: hello\n"));
    assert!(text.contains("data: world\n"));
    assert!(text.ends_with("\n\n"));

    let second = body.next().await.unwrap().unwrap();
    assert_eq!(second.as_ref(), b"data: plain\n\n");
}

#[tokio::test]
async fn stream_forwards_source_errors_in_order() {
    type Item = Result<Bytes, WebError>;
    let chunks: Vec<Item> = vec![
        Ok(Bytes::from_static(b"a")),
        Ok(Bytes::from_static(b"b")),
        Err(WebError::Internal("boom".into())),
    ];
    let stream: Pin<Box<dyn futures_util::Stream<Item = Item> + Send>> =
        Box::pin(stream::iter(chunks));
    let response = WebResponse::stream(stream);
    let ResponseBody::Stream(mut body) = response.body else {
        panic!("expected stream");
    };
    assert_eq!(body.next().await.unwrap().unwrap().as_ref(), b"a");
    assert_eq!(body.next().await.unwrap().unwrap().as_ref(), b"b");
    let err = body.next().await.unwrap().unwrap_err();
    assert!(err.to_string().contains("boom"), "{err}");
}

#[test]
fn idempotency_marks_stream_and_upgrade_non_replayable() {
    assert!(ResponseBody::Empty.is_replayable());
    assert!(ResponseBody::Bytes(Bytes::from_static(b"x")).is_replayable());
    let stream: forge_web::ByteStream =
        Box::pin(stream::empty::<Result<Bytes, WebError>>());
    assert!(!ResponseBody::Stream(stream).is_replayable());
    assert!(!ResponseBody::Upgrade(forge_web::WebUpgrade::opaque(())).is_replayable());
}
