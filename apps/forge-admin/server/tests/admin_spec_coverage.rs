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

#[cfg(any(
    feature = "orders",
    feature = "crm",
    feature = "module-distribution",
    feature = "module-mall",
    feature = "module-affiliate"
))]
#[test]
fn business_crud_openapi_is_spec_driven() {
    use forge_admin_runtime::{mount_resource_crud, PermissionPolicy};
    use forge_admin_server::openapi::{document_admin_specs_crud, with_product_schemas};
    use forge_web::{OpenApiBuilder, OpenApiInfo, Router};

    let mut api = Router::new();
    let mut business = Vec::new();
    #[cfg(feature = "orders")]
    {
        api = api.merge(mount_resource_crud::<PermissionPolicy>(
            "/admin/orders",
            "orders",
        ));
        business.push(forge_module_orders::resource_definition());
    }
    #[cfg(feature = "crm")]
    {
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
    #[cfg(feature = "module-distribution")]
    {
        api = api.merge(mount_resource_crud::<PermissionPolicy>(
            forge_module_distribution::ADMIN_ROUTE_PREFIX,
            forge_module_distribution::RESOURCE_ID,
        ));
        business.push(forge_module_distribution::DistributionModule::resource_definition());
    }
    #[cfg(feature = "module-mall")]
    {
        api = api.merge(mount_resource_crud::<PermissionPolicy>(
            forge_module_mall::ADMIN_ROUTE_PREFIX,
            forge_module_mall::RESOURCE_ID,
        ));
        business.push(forge_module_mall::MallModule::resource_definition());
    }
    #[cfg(feature = "module-affiliate")]
    {
        api = api.merge(mount_resource_crud::<PermissionPolicy>(
            forge_module_affiliate::ADMIN_ROUTE_PREFIX,
            forge_module_affiliate::RESOURCE_ID,
        ));
        business.push(forge_module_affiliate::AffiliateModule::resource_definition());
    }

    let mut docs = with_product_schemas(
        OpenApiBuilder::new(OpenApiInfo::new("forge-admin", "0.1.0"))
            .with_bearer_auth()
            .with_error_envelope(),
    );
    docs = document_admin_specs_crud(docs, &business);
    docs.build_checked(&api)
        .expect("spec-driven OpenAPI must cover assembled business CRUD routes");
}
