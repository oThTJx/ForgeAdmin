use forge_messaging_sms::{classify_tencent, TencentSmsClient, TencentSmsConfig};
use forge_module_messaging_api::{
    SendErrorClass, VerificationChannel, VerificationDelivery, VerificationDeliveryError,
    VerificationRequest,
};
use serde_json::Value;
use std::time::Duration;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn config(endpoint: String) -> TencentSmsConfig {
    TencentSmsConfig::try_new(
        "test-secret-id".into(),
        "test-secret-key".into(),
        "1400000000".into(),
        "Forge".into(),
        "1234567".into(),
        0,
        "ap-guangzhou".into(),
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
async fn sends_expected_tencent_template_payload() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "Response": {
                "SendStatusSet": [{
                    "SerialNo": "serial-123",
                    "PhoneNumber": "+8613900000000",
                    "Fee": 1,
                    "SessionContext": "",
                    "Code": "Ok",
                    "Message": "send success",
                    "IsoCountryCode": "CN"
                }],
                "RequestId": "request-123"
            }
        })))
        .mount(&server)
        .await;
    let client = TencentSmsClient::new(
        config(server.uri()),
        reqwest::Client::builder().build().unwrap(),
    )
    .unwrap();

    let receipt = client.send(&request("654321")).await.unwrap();
    assert_eq!(receipt.provider_request_id.as_deref(), Some("request-123"));
    let requests = server.received_requests().await.unwrap();
    assert_eq!(requests.len(), 1);
    let sent = &requests[0];
    assert_eq!(
        sent.headers
            .get("x-tc-action")
            .and_then(|value| value.to_str().ok()),
        Some("SendSms")
    );
    assert_eq!(
        sent.headers
            .get("x-tc-version")
            .and_then(|value| value.to_str().ok()),
        Some("2021-01-11")
    );
    assert!(sent
        .headers
        .get("authorization")
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.starts_with("TC3-HMAC-SHA256 ")));
    let body: Value = serde_json::from_slice(&sent.body).unwrap();
    assert_eq!(body["PhoneNumberSet"][0], "+8613900000000");
    assert_eq!(body["SmsSdkAppId"], "1400000000");
    assert_eq!(body["SignName"], "Forge");
    assert_eq!(body["TemplateId"], "1234567");
    assert_eq!(body["TemplateParamSet"][0], "654321");
}

#[tokio::test]
async fn maps_provider_rejection_without_retry() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "Response": {
                "Error": {
                    "Code": "FailedOperation.TemplateIncorrectOrUnapproved",
                    "Message": "template rejected"
                },
                "RequestId": "request-rejected"
            }
        })))
        .mount(&server)
        .await;
    let client = TencentSmsClient::new(
        config(server.uri()),
        reqwest::Client::builder().build().unwrap(),
    )
    .unwrap();

    let error = client.send(&request("654321")).await.unwrap_err();
    assert!(matches!(
        error,
        VerificationDeliveryError::ProviderRejected {
            code,
            request_id: Some(request_id)
        } if code == "FailedOperation.TemplateIncorrectOrUnapproved"
            && request_id == "request-rejected"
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
                .set_body_json(serde_json::json!({
                    "Response": {
                        "SendStatusSet": [{
                            "SerialNo": "late",
                            "PhoneNumber": "+8613900000000",
                            "Fee": 1,
                            "SessionContext": "",
                            "Code": "Ok",
                            "Message": "late",
                            "IsoCountryCode": "CN"
                        }],
                        "RequestId": "late"
                    }
                })),
        )
        .mount(&server)
        .await;
    let client = TencentSmsClient::new(
        config(server.uri()),
        reqwest::Client::builder()
            .timeout(Duration::from_millis(50))
            .build()
            .unwrap(),
    )
    .unwrap();

    let error = client.send(&request("654321")).await.unwrap_err();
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
    let client = TencentSmsClient::new(
        config(server.uri()),
        reqwest::Client::builder().build().unwrap(),
    )
    .unwrap();

    let error = client.send(&request("654321")).await.unwrap_err();
    assert!(matches!(
        error,
        VerificationDeliveryError::OutcomeUnknown(_)
    ));
    assert_eq!(server.received_requests().await.unwrap().len(), 1);
}

#[test]
fn ordered_params_reach_tencent() {
    let body = TencentSmsClient::new(config("https://example.com".into()), reqwest::Client::new())
        .unwrap()
        .request_body_for(
            "900001",
            &[
                ("unused_a".into(), "111".into()),
                ("unused_b".into(), "222".into()),
            ],
        )
        .unwrap();
    let s = String::from_utf8(body).unwrap();
    assert!(s.contains("\"TemplateId\":\"900001\""));
    assert!(s.contains("\"TemplateParamSet\":[\"111\",\"222\"]"));
}

#[test]
fn classification_precedence() {
    assert_eq!(
        classify_tencent("", Some(502), true).class,
        SendErrorClass::Transient
    );
    assert_eq!(
        classify_tencent("", None, false).class,
        SendErrorClass::Transient
    );
    assert_eq!(
        classify_tencent("", None, true).class,
        SendErrorClass::UnknownOutcome
    );
    assert_eq!(
        classify_tencent("LimitExceeded.PhoneNumberDailyLimit", Some(200), true).class,
        SendErrorClass::RateLimited
    );
}

#[test]
fn rejects_out_of_range_template_param_index() {
    let error = TencentSmsConfig::try_new(
        "id".into(),
        "key".into(),
        "1400000000".into(),
        "Forge".into(),
        "1234567".into(),
        10,
        "ap-guangzhou".into(),
        None,
    )
    .unwrap_err();
    assert!(error.contains("template_param_index"));
}

#[test]
fn debug_redacts_secret_key() {
    let debug = format!("{:?}", config("https://example.com".into()));
    assert!(!debug.contains("test-secret-key"));
    assert!(debug.contains("redacted"));
}
