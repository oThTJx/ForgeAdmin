//! Deeper OpenAPI schemas + shared operation helpers (STANDARDS / ROADMAP S4).

mod admin_crud;
mod approvals;
mod auth;
mod auth_sso;
mod common;
mod impersonation;
mod ops;
mod scim;
mod security;
mod session_products;
mod tenants;

pub use admin_crud::{
    collect_host_admin_resources, collect_host_ui_slots, document_admin_specs_crud,
    document_resource_crud, with_product_schemas,
};
pub use approvals::document_approval_routes;
pub use auth::document_system_routes;
pub use common::record_schema_from_spec;
pub use impersonation::document_impersonation_routes;
#[cfg(feature = "member")]
pub use ops::document_member_routes;
pub use ops::{
    document_ai_admin_routes, document_cms_routes, document_distribution_routes, document_host_ops,
    document_integrations_routes, document_mall_routes, document_messaging_routes,
    document_product_routes, document_settings_routes, document_storage_routes,
    document_task_routes,
};
pub use scim::document_scim_routes;

#[cfg(test)]
mod tests {
    use super::*;
    use forge_web_axum::{OpenApiBuilder, OpenApiInfo};

    fn is_harvested_crud_owner(owner_id: &str) -> bool {
        matches!(
            owner_id,
            "forge.module.crm" | "forge.module.mall" | "forge.module.distribution"
        )
    }

    fn harvested_business_specs() -> Vec<forge_admin_runtime::AdminResourceSpec> {
        collect_host_admin_resources()
            .into_iter()
            .filter(|spec| is_harvested_crud_owner(&spec.owner_id))
            .collect()
    }

    /// Hand-authored shards only (auth / ops / messaging / …). No Contribution harvest.
    fn hand_catalog(expose_docs: bool) -> OpenApiBuilder {
        let mut docs = with_product_schemas(
            OpenApiBuilder::new(OpenApiInfo::new("forge-admin", "0.1.0"))
                .with_bearer_auth()
                .with_error_envelope(),
        );
        docs = document_host_ops(docs, expose_docs);
        docs = document_system_routes(docs);
        docs = document_product_routes(docs);
        docs = document_messaging_routes(docs);
        docs = document_integrations_routes(docs);
        docs = document_ai_admin_routes(docs);
        #[cfg(feature = "member")]
        {
            docs = document_member_routes(docs);
        }
        docs = document_task_routes(docs);
        docs = document_storage_routes(docs);
        docs = document_mall_routes(docs);
        docs = document_cms_routes(docs);
        docs = document_distribution_routes(docs);
        docs = document_settings_routes(docs);
        docs
    }

    fn catalog(expose_docs: bool) -> OpenApiBuilder {
        document_admin_specs_crud(hand_catalog(expose_docs), &harvested_business_specs())
    }

    #[test]
    fn build_checked_matches_default_product_routes() {
        let docs = catalog(true);
        let routes = docs.documented_routes();
        docs.build_checked(&routes)
            .expect("openapi operations must be self-consistent");
    }

    #[test]
    fn build_checked_omits_docs_when_disabled() {
        let docs = catalog(false);
        let routes = docs.documented_routes();
        docs.build_checked(&routes).expect("openapi without /docs");
        assert!(
            !routes.routes().keys().any(|k| k.ends_with(" /docs")),
            "/docs must be absent when expose_docs=false"
        );
    }

    #[test]
    fn openapi_has_no_hand_duplicate_for_harvested_resource_list_paths() {
        let harvested = harvested_business_specs();
        assert!(
            !harvested.is_empty(),
            "expected at least one harvested business AdminResourceSpec"
        );

        let full = catalog(true);
        let routes = full.documented_routes();

        // Hand shards alone must leave Contribution-harvested CRUD undocumented.
        let err = hand_catalog(true)
            .build_checked(&routes)
            .expect_err("hand OpenAPI must not fully cover harvested CRUD routes");
        let msg = err.to_string();
        assert!(
            harvested.iter().any(|spec| {
                let path = format!("/admin/{}", spec.id);
                msg.contains(&path)
            }),
            "expected MissingOperation naming a harvested list path, got: {msg}"
        );

        full.build_checked(&routes)
            .expect("hand + Contribution harvest must cover every documented route");
    }

    #[test]
    fn settings_openapi_documents_the_three_config_scopes() {
        let docs = hand_catalog(true);
        let routes = docs.documented_routes();
        let json = docs.build_checked(&routes).expect("openapi builds");
        let put = serde_json::to_string(&json["paths"]["/admin/settings/{key}"]["put"])
            .expect("serialize settings PUT operation");
        for scope in ["deployment", "tenant", "tenant_product"] {
            assert!(
                put.contains(scope),
                "settings PUT must document the `{scope}` scope: {put}"
            );
        }
        assert!(
            put.contains("settings.product.write"),
            "settings PUT must name the product-scope write permission: {put}"
        );
    }
}
