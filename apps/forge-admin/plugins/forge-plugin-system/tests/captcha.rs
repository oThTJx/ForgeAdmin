use forge_plugin_system::{new_challenge, CaptchaChallenge, CaptchaStore, MemoryCaptchaStore};

#[tokio::test]
async fn challenge_renders_png_and_code() {
    let (code, image) = new_challenge().expect("render");
    assert_eq!(code.chars().count(), 4);
    // PNG magic in base64 is `iVBORw0KGgo`.
    assert!(
        image.starts_with("iVBORw0KGgo"),
        "unexpected image: {image:.16}"
    );
}

#[tokio::test]
async fn challenge_is_single_use_and_expires() {
    let store = MemoryCaptchaStore::new();
    store
        .save(CaptchaChallenge {
            id: "c1".into(),
            code: "Ab3d".into(),
            expires_at_unix: 2_000,
        })
        .await
        .unwrap();
    assert_eq!(
        store.consume("c1", 1_999).await.unwrap().as_deref(),
        Some("Ab3d")
    );
    assert_eq!(store.consume("c1", 1_999).await.unwrap(), None);

    store
        .save(CaptchaChallenge {
            id: "c2".into(),
            code: "zzzz".into(),
            expires_at_unix: 1_000,
        })
        .await
        .unwrap();
    assert_eq!(store.consume("c2", 1_001).await.unwrap(), None, "expired");
}
