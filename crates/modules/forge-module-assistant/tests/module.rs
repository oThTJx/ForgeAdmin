#[test]
fn catalog_descriptor_declares_ai_dependency_and_seams() {
    let d = forge_module_assistant::catalog_descriptor();
    assert_eq!(d.id.as_str(), forge_module_assistant::MODULE_ID);
    assert!(d
        .dependencies
        .iter()
        .any(|dep| dep.id.as_str() == forge_module_ai_api::MODULE_ID));
    assert!(d.requires.iter().any(|s| s == "ai.model_gateway"));
    assert!(d.provides.iter().any(|s| s == "ai.assistant"));
}
