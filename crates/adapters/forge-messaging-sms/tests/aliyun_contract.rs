use forge_messaging_sms::{classify_aliyun, AliyunSmsClient, AliyunSmsConfig};
use forge_module_messaging_api::{
    SendErrorClass, VerificationChannel, VerificationDelivery, VerificationDeliveryError,
    VerificationRequest,
};
use serde_json::Value;
use std::time::Duration;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn config(endpoint: String) -> AliyunSmsConfig {
    AliyunSmsConfig::try_new(
        "test-access-key".into(),
        "test-access-secret".into(),
        "Forge".into(),
        "SMS_123456".into(),
        "code".into(),
        "cn-hangzhou".into(),
        Some(endpoint),
    )
    .unwrap()
}

fn request(code: &str) -> VerificationRequest {
    VerificationRequest {
        channel: VerificationChannel::Sms,
        tenant_id: "default".into(),
        challenge_key: "challenge-1".into(),
        destination: "+8613900000000".into(),
        code: code.into(),
        expires_in_secs: 300,
        locale: forge_module_messaging_api::MessageLocale::default(),
    }
}

#[tokio::test]
async fn sends_expected_verification_template_payload() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "Code": "OK",
            "Message": "OK",
            "RequestId": "request-123",
            "BizId": "biz-123"
        })))
        .mount(&server)
        .await;

    let client = AliyunSmsClient::new(
        config(server.uri()),
        reqwest::Client::builder().build().unwrap(),
    )
    .unwrap();
    let receipt = client.send(&request("123456")).await.unwrap();

    assert_eq!(receipt.provider_request_id.as_deref(), Some("request-123"));
    let requests = server.received_requests().await.unwrap();
    assert_eq!(requests.len(), 1);
    let sent = &requests[0];
    assert_eq!(
        sent.headers
            .get("x-acs-action")
            .and_then(|value| value.to_str().ok()),
        Some("SendSms")
    );
    assert_eq!(
        sent.headers
            .get("x-acs-version")
            .and_then(|value| value.to_str().ok()),
        Some("2017-05-25")
    );
    assert!(sent
        .headers
        .get("authorization")
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.starts_with("ACS3-HMAC-SHA256 ")));
    let body: Value = serde_json::from_slice(&sent.body).unwrap();
    assert_eq!(body["PhoneNumbers"], "+8613900000000");
    assert_eq!(body["SignName"], "Forge");
    assert_eq!(body["TemplateCode"], "SMS_123456");
    let params: Value = serde_json::from_str(
        body["TemplateParam"]
            .as_str()
            .expect("TemplateParam string"),
    )
    .unwrap();
    assert_eq!(params["code"], "123456");
}

#[tokio::test]
async fn maps_provider_throttling_to_rejection_without_retry() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/"))
        .respond_with(ResponseTemplate::new(400).set_body_json(serde_json::json!({
            "Code": "Throttling",
            "Message": "request was throttled",
            "RequestId": "request-429"
        })))
        .mount(&server)
        .await;
    let client = AliyunSmsClient::new(
        config(server.uri()),
        reqwest::Client::builder().build().unwrap(),
    )
    .unwrap();

    let error = client.send(&request("123456")).await.unwrap_err();
    assert!(matches!(
        error,
        VerificationDeliveryError::ProviderRejected {
            code,
            request_id: Some(request_id),
        } if code == "Throttling" && request_id == "request-429"
    ));
    assert_eq!(server.received_requests().await.unwrap().len(), 1);
}

#[tokio::test]
async fn timeout_is_outcome_unknown_without_retry() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_delay(Duration::from_millis(200))
                .set_body_json(serde_json::json!({ "Code": "OK", "RequestId": "late" })),
        )
        .mount(&server)
        .await;
    let client = AliyunSmsClient::new(
        config(server.uri()),
        reqwest::Client::builder()
            .timeout(Duration::from_millis(50))
            .build()
            .unwrap(),
    )
    .unwrap();

    let error = client.send(&request("123456")).await.unwrap_err();
    assert!(matches!(
        error,
        VerificationDeliveryError::OutcomeUnknown(_)
    ));
    tokio::time::sleep(Duration::from_millis(220)).await;
    assert_eq!(server.received_requests().await.unwrap().len(), 1);
}

#[tokio::test]
async fn server_error_is_outcome_unknown_without_retry() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/"))
        .respond_with(ResponseTemplate::new(503).set_body_string("unavailable"))
        .mount(&server)
        .await;
    let client = AliyunSmsClient::new(
        config(server.uri()),
        reqwest::Client::builder().build().unwrap(),
    )
    .unwrap();

    let error = client.send(&request("123456")).await.unwrap_err();
    assert!(matches!(
        error,
        VerificationDeliveryError::OutcomeUnknown(_)
    ));
    assert_eq!(server.received_requests().await.unwrap().len(), 1);
}

#[tokio::test]
async fn oversized_response_is_rejected_without_buffering_success_claim() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(vec![b'x'; 70 * 1024]))
        .mount(&server)
        .await;
    let client = AliyunSmsClient::new(
        config(server.uri()),
        reqwest::Client::builder().build().unwrap(),
    )
    .unwrap();

    let error = client.send(&request("123456")).await.unwrap_err();
    assert!(matches!(
        error,
        VerificationDeliveryError::OutcomeUnknown(_)
    ));
}

#[test]
fn keyed_params_reach_aliyun() {
    let body = AliyunSmsClient::new(config("https://example.com".into()), reqwest::Client::new())
        .unwrap()
        .request_body_for("SMS_900", &[("code".into(), "654321".into())])
        .unwrap();
    let outer: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(outer["TemplateCode"], "SMS_900");
    let params: Value = serde_json::from_str(
        outer["TemplateParam"]
            .as_str()
            .expect("TemplateParam string"),
    )
    .unwrap();
    assert_eq!(params["code"], "654321");
}

#[test]
fn classification_precedence() {
    assert_eq!(
        classify_aliyun("isv.BUSINESS_LIMIT_CONTROL", Some(200), true).class,
        SendErrorClass::RateLimited
    );
    assert_eq!(
        classify_aliyun("", Some(502), true).class,
        SendErrorClass::Transient
    );
    assert_eq!(
        classify_aliyun("", None, false).class,
        SendErrorClass::Transient
    );
    assert_eq!(
        classify_aliyun("", None, true).class,
        SendErrorClass::UnknownOutcome
    );
}

#[test]
fn rejects_missing_template_code() {
    let error = AliyunSmsConfig::try_new(
        "ak".into(),
        "secret".into(),
        "Forge".into(),
        "  ".into(),
        "code".into(),
        "cn-hangzhou".into(),
        None,
    )
    .unwrap_err();
    assert!(error.contains("template_code"));
}

#[test]
fn debug_redacts_access_key_secret() {
    let debug = format!("{:?}", config("https://example.com".into()));
    assert!(!debug.contains("test-access-secret"));
    assert!(debug.contains("redacted"));
}

#[tokio::test]
async fn transport_never_marks_unparseable_2xx_as_sent() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/"))
        .respond_with(ResponseTemplate::new(200).set_body_string("<html>proxy</html>"))
        .mount(&server)
        .await;
    let client = AliyunSmsClient::new(
        config(server.uri()),
        reqwest::Client::builder().build().unwrap(),
    )
    .unwrap();
    let message = forge_module_messaging_api::SmsMessage::new(
        "+8613900000000",
        "SMS_900",
        vec![("code".into(), "123456".into())],
    );
    let error = forge_module_messaging_api::SmsTransport::send_message(&client, &message)
        .await
        .unwrap_err();
    assert_eq!(error.class, SendErrorClass::UnknownOutcome);
    assert_eq!(server.received_requests().await.unwrap().len(), 1);
}
