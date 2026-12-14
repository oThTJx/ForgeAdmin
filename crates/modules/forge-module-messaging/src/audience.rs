//! Audience resolvers (static / fn / shared).

use forge_module_messaging_api::{ApiError, Audience, AudienceResolver, MsgFuture};
use std::sync::Arc;

pub struct StaticAudienceResolver {
    pub all_user_ids: Vec<String>,
}

impl AudienceResolver for StaticAudienceResolver {
    fn resolve_user_ids<'a>(
        &'a self,
        audience: &'a Audience,
        _tenant: Option<&'a str>,
    ) -> MsgFuture<'a, Vec<String>> {
        // Test doubles ignore tenant; production uses CatalogAudienceResolver.
        Box::pin(async move {
            Ok(match audience {
                Audience::All => self.all_user_ids.clone(),
                Audience::Users { ids } => ids.clone(),
                Audience::Roles { .. } | Audience::Depts { .. } => {
                    return Err(ApiError::Invalid(
                        "static resolver cannot expand roles/depts".into(),
                    ));
                }
            })
        })
    }
}

/// Function-backed resolver for host tests.
pub struct FnAudienceResolver<F>
where
    F: Fn(&Audience, Option<&str>) -> Result<Vec<String>, String> + Send + Sync + 'static,
{
    pub resolve: F,
}

impl<F> AudienceResolver for FnAudienceResolver<F>
where
    F: Fn(&Audience, Option<&str>) -> Result<Vec<String>, String> + Send + Sync + 'static,
{
    fn resolve_user_ids<'a>(
        &'a self,
        audience: &'a Audience,
        tenant: Option<&'a str>,
    ) -> MsgFuture<'a, Vec<String>> {
        Box::pin(async move { (self.resolve)(audience, tenant).map_err(ApiError::Internal) })
    }
}

pub type SharedAudience = Arc<dyn AudienceResolver>;
