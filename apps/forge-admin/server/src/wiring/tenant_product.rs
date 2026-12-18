use forge_auth::{AuthError, TenantProductInstanceResolver};
use forge_kernel::core::{TenantId, TenantProductScope};
use forge_module_system::{SharedCatalog, TenantProductStatus};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

/// Resolves an explicit `tenant_product_id` header to an active instance from
/// the tenant catalog. Used by member and public product-scoped routes.
pub struct CatalogTenantProductResolver {
    catalog: SharedCatalog,
}

impl CatalogTenantProductResolver {
    pub fn new(catalog: SharedCatalog) -> Self {
        Self { catalog }
    }
}

pub fn shared(catalog: SharedCatalog) -> Arc<dyn TenantProductInstanceResolver> {
    Arc::new(CatalogTenantProductResolver::new(catalog))
}

impl TenantProductInstanceResolver for CatalogTenantProductResolver {
    fn resolve<'a>(
        &'a self,
        tenant_product_id: &'a str,
    ) -> Pin<
        Box<
            dyn Future<Output = Result<Option<TenantProductScope>, AuthError>> + Send + 'a,
        >,
    > {
        let catalog = self.catalog.clone();
        let id = tenant_product_id.to_string();
        Box::pin(async move {
            // Instances are registry metadata resolved before the request has a
            // tenant context; read under the platform pool, then bind the
            // returned scope to the caller.
            let instance = forge_kernel::core::with_tenant(
                forge_kernel::core::TenantContext::Global,
                catalog.get_tenant_product_instance_by_id(id),
            )
            .await
            .map_err(|error| AuthError::Message(format!("tenant product lookup: {error:?}")))?
            .filter(|row| row.status == TenantProductStatus::Active);
            let Some(instance) = instance else {
                return Ok(None);
            };
            let tenant_id = TenantId::new(instance.tenant_id)
                .map_err(|error| AuthError::Message(format!("invalid tenant id: {error}")))?;
            Ok(Some(TenantProductScope {
                tenant_id,
                tenant_product_id: instance.id,
            }))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wiring::http::public_product_scope_middleware;
    use axum::body::Body;
    use axum::extract::Request;
    use axum::routing::get;
    use axum::{Json, Router};
    use forge_auth::AuthError;
    use serde_json::Value;
    use tower::ServiceExt;

    struct FakeResolver;

    impl TenantProductInstanceResolver for FakeResolver {
        fn resolve<'a>(
            &'a self,
            tenant_product_id: &'a str,
        ) -> Pin<
            Box<
                dyn Future<
                        Output = Result<Option<TenantProductScope>, AuthError>,
                    > + Send
                    + 'a,
            >,
        > {
            let ok = tenant_product_id == "default:mall";
            Box::pin(async move {
                if !ok {
                    return Ok(None);
                }
                Ok(Some(TenantProductScope {
                    tenant_id: TenantId::new("default").unwrap(),
                    tenant_product_id: "default:mall".into(),
                }))
            })
        }
    }

    async fn scope_handler() -> Json<Value> {
        Json(serde_json::json!({
            "tenant_product_id": forge_kernel::core::current_tenant_product_id(),
        }))
    }

    #[tokio::test]
    async fn public_product_header_sets_context_and_rejects_invalid_instance() {
        let resolver: Option<Arc<dyn TenantProductInstanceResolver>> =
            Some(Arc::new(FakeResolver));
        let app = Router::new()
            .route("/content/demo", get(scope_handler))
            .layer(axum::middleware::from_fn(move |req, next| {
                let resolver = resolver.clone();
                async move { public_product_scope_middleware(resolver, req, next).await }
            }));

        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/content/demo")
                    .header("x-forge-tenant-product", "default:mall")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), http::StatusCode::OK);
        let body: Value = serde_json::from_slice(
            &axum::body::to_bytes(response.into_body(), usize::MAX)
                .await
                .unwrap(),
        )
        .unwrap();
        assert_eq!(body["tenant_product_id"], "default:mall");

        let invalid = app
            .oneshot(
                Request::builder()
                    .uri("/content/demo")
                    .header("x-forge-tenant-product", "default:other")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(invalid.status(), http::StatusCode::FORBIDDEN);
    }
}
