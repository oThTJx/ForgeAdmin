use forge_module_integrations::find_provider;

#[test]
fn s3_catalog_exposes_direct_upload_fields() {
    let s3 = find_provider("s3").expect("s3 provider");
    assert!(s3
        .fields
        .iter()
        .any(|field| field.key == "public_endpoint" && field.control == "url"));
    assert!(s3.fields.iter().any(|field| {
        field.key == "direct_upload"
            && field.control == "switch"
            && field.default_value.as_deref() == Some("false")
    }));
}
