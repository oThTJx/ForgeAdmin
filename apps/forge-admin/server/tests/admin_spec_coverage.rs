//! Host-wide AdminResourceSpec coverage for built-in capabilities + extensions.

use forge_admin_server::{collect_host_admin_resources, record_schema_from_spec};
use forge_contracts::admin::{
    AdminResourceSpec, FieldKind, FieldSpec, FieldValidation, FieldVisibility,
};
use serde_json::json;
use std::collections::BTreeSet;

fn expected_resource_ids() -> BTreeSet<&'static str> {
    let mut ids = BTreeSet::from([
        "system.users",
        "system.roles",
        "system.menus",
        "system.depts",
        "system.dict_types",
        "system.dict_items",
        "system.params",
        "system.sessions",
        "system.login_logs",
        "system.audit",
        "system.monitor",
        "task.jobs",
        "task.schedules",
        "storage.files",
        "messaging.inbox",
        "messaging.campaigns",
        "messaging.deliveries",
    ]);
    #[cfg(feature = "orders")]
    {
        ids.insert("orders");
    }
    #[cfg(feature = "crm")]
    {
        ids.extend([
            "customers",
            "contacts",
            "opportunities",
            "activities",
            "products",
        ]);
    }
    #[cfg(feature = "module-distribution")]
    {
        ids.insert("distribution.plan");
    }
    #[cfg(feature = "module-mall")]
    {
        ids.insert("mall.order");
    }
    #[cfg(feature = "module-affiliate")]
    {
        ids.insert("affiliate.settlement");
    }
    ids
}

#[test]
fn every_host_resource_has_complete_admin_spec() {
    let resources = collect_host_admin_resources();
    let known: BTreeSet<String> = resources.iter().map(|r| r.id.clone()).collect();
    let expected = expected_resource_ids();

    for id in &expected {
        assert!(known.contains(*id), "missing AdminResourceSpec for `{id}`");
    }

    for spec in &resources {
        assert!(
            expected.contains(spec.id.as_str()),
            "unexpected resource `{}` — update expected_resource_ids",
            spec.id
        );
        spec.validate_in(&known)
            .unwrap_or_else(|e| panic!("{}: {e}", spec.id));

        assert!(!spec.owner_id.is_empty(), "{} missing owner_id", spec.id);
        assert!(
            !spec.permissions.access.is_empty(),
            "{} missing access permission",
            spec.id
        );
        assert!(!spec.fields.is_empty(), "{} must declare fields", spec.id);
        assert!(
            spec.views.list.enabled,
            "{} list view must be enabled",
            spec.id
        );

        for field in &spec.fields {
            assert!(
                matches!(
                    field.kind,
                    FieldKind::Text
                        | FieldKind::Int
                        | FieldKind::Float
                        | FieldKind::Bool
                        | FieldKind::Timestamp
                        | FieldKind::Date
                        | FieldKind::Json
                        | FieldKind::Uuid
                        | FieldKind::Decimal
                        | FieldKind::Enum
                ),
                "{} field {} missing kind",
                spec.id,
                field.key
            );
            let _ = (
                field.list,
                field.form,
                field.detail,
                FieldVisibility::Hidden,
            );
        }

        let schema = record_schema_from_spec(spec);
        assert_eq!(schema["type"], "object");
        assert!(
            schema["properties"]
                .as_object()
                .map(|m| !m.is_empty())
                .unwrap_or(false),
            "{} OpenAPI schema empty",
            spec.id
        );
    }
}

#[test]
fn openapi_record_schema_emits_field_validation_constraints() {
    let spec = AdminResourceSpec::new("demo.items", "demo.items.access")
        .field(
            FieldSpec::text("title")
                .required()
                .with_validation(FieldValidation {
                    min_length: Some(2),
                    max_length: Some(40),
                    pattern: Some(r"^[A-Za-z0-9 _-]+$".into()),
                    ..Default::default()
                }),
        )
        .field(FieldSpec::int("qty").with_validation(FieldValidation {
            min: Some(1.0),
            max: Some(99.0),
            ..Default::default()
        }))
        .field(
            FieldSpec::new("status", FieldKind::Enum)
                .required()
                .with_validation(FieldValidation {
                    enum_values: vec!["open".into(), "closed".into()],
                    ..Default::default()
                }),
        )
        .field({
            let mut note = FieldSpec::text("note");
            note.default = Some(json!("n/a"));
            note
        });

    let schema = record_schema_from_spec(&spec);
    let required = schema["required"].as_array().expect("required");
    assert!(required.iter().any(|v| v == "title"));
    assert!(required.iter().any(|v| v == "status"));
    assert!(!required.iter().any(|v| v == "note"));

    assert_eq!(schema["properties"]["title"]["minLength"], json!(2));
    assert_eq!(schema["properties"]["title"]["maxLength"], json!(40));
    assert_eq!(
        schema["properties"]["title"]["pattern"],
        json!(r"^[A-Za-z0-9 _-]+$")
    );
    assert_eq!(schema["properties"]["qty"]["minimum"], json!(1.0));
    assert_eq!(schema["properties"]["qty"]["maximum"], json!(99.0));
    assert_eq!(
        schema["properties"]["status"]["enum"],
        json!(["open", "closed"])
    );
    assert_eq!(schema["properties"]["note"]["default"], json!("n/a"));
}

#[test]
fn required_relations_are_declared() {
    let resources = collect_host_admin_resources();
    let by_id: std::collections::BTreeMap<_, _> =
        resources.iter().map(|r| (r.id.as_str(), r)).collect();

    let users = by_id["system.users"];
    assert!(users
        .relations
        .iter()
        .any(|r| r.target_resource == "system.depts"));
    assert!(users
        .relations
        .iter()
        .any(|r| r.target_resource == "system.roles"));

    let schedules = by_id["task.schedules"];
    assert!(schedules
        .relations
        .iter()
        .any(|r| r.target_resource == "task.jobs" && r.local_key == "job"));

    #[cfg(feature = "crm")]
    {
        let contacts = by_id["contacts"];
        assert!(contacts
            .relations
            .iter()
            .any(|r| r.target_resource == "customers"));
        let opportunities = by_id["opportunities"];
        assert!(opportunities
            .relations
            .iter()
            .any(|r| r.target_resource == "customers"));
        let customers = by_id["customers"];
        assert!(customers.relations.iter().any(|r| r.name == "contacts"));
        assert!(customers
            .relations
            .iter()
            .any(|r| r.name == "opportunities"));
        assert!(customers.relations.iter().any(|r| r.name == "activities"));
    }
}

#[cfg(any(feature = "orders", feature = "crm"))]
#[test]
fn business_crud_openapi_is_spec_driven() {
    use forge_admin_runtime::PermissionPolicy;
    use forge_admin_server::openapi_catalog::{
        document_admin_specs_crud, document_host_ops, document_messaging_routes,
        document_storage_routes, document_system_routes, document_task_routes,
        with_product_schemas,
    };
    use forge_kernel::module::ModuleAppBuilder;
    use forge_module_storage::StorageModule;
    use forge_module_system::SystemModule;
    use forge_module_task::TaskModule;
    use forge_web::{
        HandlerFn, Json, OpenApiBuilder, OpenApiInfo, PublicRouterContribution, Router,
        RouterContribution,
    };
    use serde_json::json;

    async fn ok() -> Json<serde_json::Value> {
        Json(json!({ "ok": true }))
    }

    let mut app = ModuleAppBuilder::new()
        .module(SystemModule)
        .module(TaskModule)
        .module(StorageModule)
        .build()
        .expect("module routers");
    let public_routes = app
        .contributions_mut()
        .take::<PublicRouterContribution>()
        .unwrap_or_default()
        .router;
    let protected_routes = app
        .contributions_mut()
        .take::<RouterContribution>()
        .unwrap_or_default()
        .router;

    let messaging_stubs = Router::new()
        .get("/admin/messaging/inbox", HandlerFn::new(ok))
        .post("/admin/messaging/inbox/read", HandlerFn::new(ok))
        .post("/admin/messaging/inbox/read-all", HandlerFn::new(ok))
        .get("/admin/messaging/campaigns", HandlerFn::new(ok))
        .get("/admin/messaging/campaigns/{id}", HandlerFn::new(ok))
        .post("/admin/messaging/campaigns/send", HandlerFn::new(ok))
        .get("/admin/messaging/deliveries", HandlerFn::new(ok))
        .post("/admin/messaging/notify", HandlerFn::new(ok));
    let mut api = Router::new()
        .get("/health", HandlerFn::new(ok))
        .get("/ready", HandlerFn::new(ok))
        .get("/metrics", HandlerFn::new(ok))
        .get("/docs", HandlerFn::new(ok))
        .get("/realtime/ws", HandlerFn::new(ok))
        .nest("", messaging_stubs)
        .nest("", public_routes)
        .nest("", protected_routes);
    #[cfg(feature = "mcp-http")]
    {
        api = api.post("/mcp", HandlerFn::new(ok));
    }
    #[cfg(feature = "assistant")]
    {
        api = api
            .post("/admin/assistant/chat", HandlerFn::new(ok))
            .post("/assistant/chat", HandlerFn::new(ok))
            .post("/assistant/escalate", HandlerFn::new(ok));
    }
    #[cfg(feature = "agent-run")]
    {
        api = api
            .post("/admin/runs", HandlerFn::new(ok))
            .post("/admin/runs/{id}/review", HandlerFn::new(ok));
    }

    let mut business = Vec::new();
    #[cfg(feature = "orders")]
    {
        use forge_admin_runtime::mount_resource_crud;
        api = api.merge(mount_resource_crud::<PermissionPolicy>(
            "/admin/orders",
            "orders",
        ));
        business.push(forge_module_orders::resource_definition());
    }
    #[cfg(feature = "crm")]
    {
        use forge_admin_runtime::mount_resource_crud;
        api = api
            .merge(mount_resource_crud::<PermissionPolicy>(
                "/admin/customers",
                "customers",
            ))
            .merge(mount_resource_crud::<PermissionPolicy>(
                "/admin/contacts",
                "contacts",
            ))
            .merge(mount_resource_crud::<PermissionPolicy>(
                "/admin/opportunities",
                "opportunities",
            ))
            .merge(mount_resource_crud::<PermissionPolicy>(
                "/admin/activities",
                "activities",
            ))
            .merge(mount_resource_crud::<PermissionPolicy>(
                "/admin/products",
                "products",
            ));
        business.extend(forge_module_crm::resource_definitions());
    }

    let mut docs = with_product_schemas(
        OpenApiBuilder::new(OpenApiInfo::new("forge-admin", "0.1.0"))
            .with_bearer_auth()
            .with_error_envelope(),
    );
    docs = document_host_ops(docs, true);
    docs = document_system_routes(docs);
    docs = document_messaging_routes(docs);
    docs = document_task_routes(docs);
    docs = document_storage_routes(docs);
    docs = document_admin_specs_crud(docs, &business);
    docs.build_checked(&api)
        .expect("spec-driven OpenAPI must cover assembled business CRUD routes");
}
