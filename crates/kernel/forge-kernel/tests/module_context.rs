use forge_kernel::core::{
    is_valid_tenant_id, validate_tenant_id, ActorKind, CoreError, IdempotencyKey, Identity,
    ModuleContext, ModuleId, TenantId, IDEMPOTENCY_KEY_MAX_LEN, TENANT_ID_MAX_LEN,
};

#[test]
fn tenant_id_rejects_empty() {
    assert!(TenantId::new("").is_err());
    assert_eq!(TenantId::new("t1").unwrap().as_str(), "t1");
}

#[test]
fn tenant_id_is_path_safe_and_canonical() {
    assert!(is_valid_tenant_id("tenant-b"));
    assert!(is_valid_tenant_id("t_1"));
    assert!(is_valid_tenant_id("0"));
    assert!(!is_valid_tenant_id(""));
    assert!(!is_valid_tenant_id("Tenant"));
    assert!(!is_valid_tenant_id("tenant/b"));
    assert!(!is_valid_tenant_id("../etc"));
    assert!(!is_valid_tenant_id("tenant b"));
    assert!(!is_valid_tenant_id(&"a".repeat(TENANT_ID_MAX_LEN + 1)));
    assert_eq!(validate_tenant_id(" tenant-a ").unwrap(), "tenant-a");
    assert!(TenantId::new("tenant/b").is_err());
}

#[test]
fn idempotency_key_enforces_length_bound() {
    assert!(IdempotencyKey::new("").is_err());
    assert!(IdempotencyKey::new("k".repeat(IDEMPOTENCY_KEY_MAX_LEN + 1)).is_err());
    assert_eq!(IdempotencyKey::new("abc").unwrap().as_str(), "abc");
}

#[test]
fn system_actors_are_distinguishable() {
    let ctx = ModuleContext::system(ModuleId::new("forge.module.sample"), "trace-1");
    match &ctx.actor {
        ActorKind::System { module } => assert_eq!(module.as_str(), "forge.module.sample"),
        other => panic!("expected system actor, got {other:?}"),
    }
    assert_eq!(ctx.trace_id, "trace-1");
}

#[test]
fn require_user_rejects_system_actor() {
    let ctx = ModuleContext::system(ModuleId::new("forge.module.sample"), "t");
    match ctx.require_user() {
        Err(CoreError::Message(msg)) => assert!(msg.contains("system") || msg.contains("user")),
        other => panic!("expected require_user failure, got {other:?}"),
    }
}

#[test]
fn require_user_accepts_user_actor() {
    let identity = Identity {
        user_id: Some("u1".into()),
        ..Identity::default()
    };
    let ctx = ModuleContext {
        identity: identity.clone(),
        tenant: None,
        trace_id: "tr".into(),
        actor: ActorKind::User,
    };
    let got = ctx.require_user().expect("user");
    assert_eq!(got.user_id.as_deref(), Some("u1"));
}

#[test]
fn descriptor_depends_on_contract_records_requirement() {
    use forge_kernel::module::ModuleDescriptor;
    let desc = ModuleDescriptor::new("forge.module.mall")
        .depends_on_contract("forge.module.distribution", "^0.2.0");
    let dep = desc
        .dependencies
        .iter()
        .find(|d| d.id.as_str() == "forge.module.distribution")
        .expect("dep");
    assert_eq!(dep.contract_req.as_deref(), Some("^0.2.0"));
}
