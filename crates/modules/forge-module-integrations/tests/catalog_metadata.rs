use forge_module_integrations::{catalog, catalog_json, find_provider};

#[test]
fn smtp_catalog_exposes_structured_field_metadata() {
    let smtp = find_provider("smtp").expect("smtp provider");
    assert_eq!(smtp.probe_mode, "delivery");
    assert!(smtp.fields.iter().any(|field| {
        field.key == "host"
            && field.control == "text"
            && field.required
            && !field.secret
            && field.label_zh == "SMTP 服务器"
    }));
    assert!(smtp.fields.iter().any(|field| {
        field.key == "tls" && field.control == "select" && field.options == &["starttls", "ssl"]
    }));
    assert!(smtp.fields.iter().any(|field| field.key == "reply_to"));
    assert!(smtp.fields.iter().any(|field| field.key == "from_name"));
    assert!(smtp
        .fields
        .iter()
        .any(|field| field.key == "connection_timeout_seconds"));
    assert!(smtp
        .fields
        .iter()
        .any(|field| { field.key == "password" && field.secret && field.control == "password" }));
}

#[test]
fn catalog_json_keeps_legacy_keys_and_adds_field_schema() {
    let catalog = catalog_json();
    let s3 = catalog
        .as_array()
        .expect("catalog array")
        .iter()
        .find(|row| row["provider_key"] == "s3")
        .expect("s3 provider");
    assert_eq!(s3["probe_mode"], "connectivity");
    assert!(s3["config_fields"]
        .as_array()
        .expect("config fields")
        .iter()
        .any(|field| field == "bucket"));
    assert!(s3["fields"]
        .as_array()
        .expect("field schema")
        .iter()
        .any(|field| field["key"] == "secret_access_key" && field["secret"] == true));
    assert!(s3["fields"]
        .as_array()
        .expect("field schema")
        .iter()
        .any(|field| {
            field["key"] == "secret_access_key"
                && field["visible_when"]["key"] == "credential_mode"
                && field["visible_when"]["equals"] == "static"
        }));
}

#[test]
fn storage_catalog_lists_local_before_s3() {
    let positions = catalog()
        .iter()
        .enumerate()
        .filter(|(_, provider)| provider.kind == "storage")
        .map(|(index, provider)| (provider.provider_key, index))
        .collect::<Vec<_>>();
    assert_eq!(positions[0].0, "local");
    assert_eq!(positions[1].0, "s3");
}

#[test]
fn local_provider_needs_no_secret_or_config() {
    let local = find_provider("local").expect("local provider");
    assert_eq!(local.kind, "storage");
    assert_eq!(local.probe_mode, "connectivity");
    assert!(local.fields.is_empty());
    assert!(local.secret_fields().is_empty());
    assert!(local.config_fields().is_empty());
}

#[test]
fn s3_catalog_exposes_addressing_and_credential_modes() {
    let s3 = find_provider("s3").expect("s3 provider");
    assert!(s3.fields.iter().any(|field| {
        field.key == "addressing_style"
            && field.control == "select"
            && field.options == &["path", "virtual_host"]
            && field.default_value == Some("path")
    }));
    assert!(s3.fields.iter().any(|field| {
        field.key == "credential_mode"
            && field.control == "select"
            && field.options == &["ambient", "static", "assume_role"]
            && field.default_value == Some("ambient")
    }));
    assert!(s3.fields.iter().any(|field| {
        field.key == "access_key_id"
            && field.visible_when == Some(("credential_mode", "static"))
            && field.required_when == Some(("credential_mode", "static"))
    }));
    assert!(s3.fields.iter().any(|field| {
        field.key == "role_arn"
            && field.visible_when == Some(("credential_mode", "assume_role"))
            && field.required_when == Some(("credential_mode", "assume_role"))
    }));
}

#[test]
fn sms_verification_providers_are_explicit_delivery_probes() {
    for key in ["aliyun_sms", "tencent_sms"] {
        let provider = find_provider(key).expect("SMS provider");
        assert_eq!(provider.probe_mode, "delivery");
        assert!(provider
            .fields
            .iter()
            .any(|field| field.key == "template_code" || field.key == "template_id"));
    }
}
