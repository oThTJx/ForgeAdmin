use forge_module_assistant::AssistantRuntimeSlot;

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

#[test]
fn runtime_slot_starts_uninitialized_from_operator_config() {
    let operator_value = toml::Value::Table(toml::toml! {
        [operator]
        instructions = "ops"
    });
    let slot = AssistantRuntimeSlot::new(Some(operator_value), None, false).unwrap();
    assert!(slot.get().is_none());
    assert!(!slot.has_customer());
    assert!(!slot.has_knowledge());
}
