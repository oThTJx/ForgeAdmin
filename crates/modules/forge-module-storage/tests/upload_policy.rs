use std::collections::BTreeSet;

use forge_module_storage::{
    resolve_upload_policy, FileFormat, UploadBoundary, UploadPolicy, UploadPolicyOverrides,
};

fn boundary() -> UploadBoundary {
    UploadBoundary {
        revision: 7,
        max_file_bytes: 20 * 1024 * 1024,
        allowed_formats: BTreeSet::from([FileFormat::Png, FileFormat::Jpeg, FileFormat::Pdf]),
        max_image_width: 4096,
        max_image_height: 4096,
        max_image_pixels: 16_000_000,
        quota_bytes_per_owner: 0,
        upload_intent_ttl_secs: 900,
        updated_at_unix: 0,
        updated_by: "system".into(),
    }
}

fn policy(overrides: UploadPolicyOverrides) -> UploadPolicy {
    UploadPolicy {
        key: "avatar".into(),
        name_zh: "头像".into(),
        name_en: "Avatar".into(),
        description_zh: String::new(),
        description_en: String::new(),
        enabled: true,
        built_in: true,
        revision: 3,
        overrides,
        updated_at_unix: 0,
        updated_by: "system".into(),
    }
}

#[test]
fn format_catalog_maps_extensions_and_mimes() {
    assert_eq!(FileFormat::from_extension("JPG"), Some(FileFormat::Jpeg));
    assert_eq!(FileFormat::from_extension("docx"), Some(FileFormat::Docx));
    assert_eq!(FileFormat::Png.descriptor().content_type, "image/png");
    assert!(FileFormat::from_extension("svg").is_none());
}

#[test]
fn policy_inherits_and_tightens_global() {
    let effective = resolve_upload_policy(
        &boundary(),
        &policy(UploadPolicyOverrides {
            max_file_bytes: Some(2 * 1024 * 1024),
            allowed_formats: Some(BTreeSet::from([FileFormat::Png])),
            min_image_width: Some(64),
            min_image_height: Some(64),
            max_image_width: Some(2048),
            max_image_height: Some(2048),
            max_image_pixels: Some(4_000_000),
        }),
    )
    .unwrap();
    assert_eq!(effective.max_file_bytes, 2 * 1024 * 1024);
    assert_eq!(effective.allowed_formats, BTreeSet::from([FileFormat::Png]));
    assert_eq!(effective.max_image_pixels, 4_000_000);
}

#[test]
fn policy_cannot_expand_boundary() {
    let err = resolve_upload_policy(
        &boundary(),
        &policy(UploadPolicyOverrides {
            allowed_formats: Some(BTreeSet::from([FileFormat::Png, FileFormat::Zip])),
            ..UploadPolicyOverrides::default()
        }),
    )
    .unwrap_err();
    assert!(matches!(
        err,
        forge_module_storage::PolicyValidationError::FormatNotInBoundary(FileFormat::Zip)
    ));
}

#[test]
fn policy_rejects_impossible_image_bounds() {
    let err = resolve_upload_policy(
        &boundary(),
        &policy(UploadPolicyOverrides {
            min_image_width: Some(3000),
            max_image_width: Some(2000),
            ..UploadPolicyOverrides::default()
        }),
    )
    .unwrap_err();
    assert!(matches!(
        err,
        forge_module_storage::PolicyValidationError::InvalidImageBounds
    ));
}

#[test]
fn effective_policy_digest_is_stable() {
    let effective = resolve_upload_policy(&boundary(), &policy(Default::default())).unwrap();
    assert_eq!(effective.digest().unwrap(), effective.digest().unwrap());
    assert_eq!(effective.digest().unwrap().len(), 64);
}
