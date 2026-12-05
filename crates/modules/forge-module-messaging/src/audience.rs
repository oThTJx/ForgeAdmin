//! Host-injected audience resolvers.

use forge_module_messaging_api::{ApiError, Audience, AudienceResolver, MsgFuture};
use std::sync::Arc;

/// Fixed list resolver for tests / single-tenant demos.
pub struct StaticAudienceResolver {
    pub all_user_ids: Vec<String>,
}

impl AudienceResolver for StaticAudienceResolver {
    fn resolve_user_ids<'a>(&'a self, audience: &'a Audience) -> MsgFuture<'a, Vec<String>> {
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

/// Callback-based resolver so the host can close over SharedUsers/SharedCatalog
/// without this module depending on system impl.
pub struct FnAudienceResolver<F>
where
    F: Fn(&Audience) -> Result<Vec<String>, String> + Send + Sync + 'static,
{
    pub resolve: F,
}

impl<F> AudienceResolver for FnAudienceResolver<F>
where
    F: Fn(&Audience) -> Result<Vec<String>, String> + Send + Sync + 'static,
{
    fn resolve_user_ids<'a>(&'a self, audience: &'a Audience) -> MsgFuture<'a, Vec<String>> {
        Box::pin(async move {
            (self.resolve)(audience).map_err(ApiError::Internal)
        })
    }
}

pub type SharedAudience = Arc<dyn AudienceResolver>;
