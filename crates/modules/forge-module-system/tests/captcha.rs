use forge_module_system::{
    new_slider_challenge, verify_slider_code, CaptchaChallenge, CaptchaStore, MemoryCaptchaStore,
};

#[tokio::test]
async fn slider_challenge_renders_png_pair() {
    let c = new_slider_challenge().expect("render");
    assert!(c.answer_x > 20);
    assert_eq!(c.width, 340);
    assert_eq!(c.piece_size, 52);
    assert!(
        c.background_base64.starts_with("iVBORw0KGgo"),
        "unexpected bg: {:.16}",
        c.background_base64
    );
    assert!(
        c.piece_base64.starts_with("iVBORw0KGgo"),
        "unexpected piece: {:.16}",
        c.piece_base64
    );
    assert!(verify_slider_code(
        &c.answer_x.to_string(),
        &(c.answer_x as i32 - 4).to_string()
    ));
    assert!(!verify_slider_code(
        &c.answer_x.to_string(),
        &(c.answer_x as i32 + 12).to_string()
    ));
}

#[tokio::test]
async fn challenge_is_single_use_and_expires() {
    let store = MemoryCaptchaStore::new();
    store
        .save(CaptchaChallenge {
            id: "c1".into(),
            code: "142".into(),
            expires_at_unix: 2_000,
        })
        .await
        .unwrap();
    assert_eq!(
        store.consume("c1", 1_999).await.unwrap().as_deref(),
        Some("142")
    );
    assert_eq!(store.consume("c1", 1_999).await.unwrap(), None);

    store
        .save(CaptchaChallenge {
            id: "c2".into(),
            code: "90".into(),
            expires_at_unix: 1_000,
        })
        .await
        .unwrap();
    assert_eq!(store.consume("c2", 1_001).await.unwrap(), None, "expired");
}

