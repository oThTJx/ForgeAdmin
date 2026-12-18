//! Host effective-permissions resolver: shell ceiling ∩ role grants (Task 28).

use forge_auth::{
    EffectivePermissionsFuture, EffectivePermissionsResolver, SessionRecord, UserAccount,
};
use forge_module_system::{SharedCatalog, SharedProductRegistry};
use std::sync::Arc;

pub struct ShellEffectivePermissions {
    catalog: SharedCatalog,
    products: SharedProductRegistry,
}

impl EffectivePermissionsResolver for ShellEffectivePermissions {
    fn resolve<'a>(
        &'a self,
        session: &'a SessionRecord,
        user: &'a UserAccount,
    ) -> EffectivePermissionsFuture<'a> {
        Box::pin(async move {
            self.products
                .ensure_fresh(std::time::Duration::from_secs(5))
                .await?;
            let snapshot = self.products.snapshot();
            forge_module_system::effective_auth::resolve_effective_permissions(
                self.catalog.as_ref(),
                snapshot.as_ref(),
                user,
                session,
            )
            .await
        })
    }
}

pub fn shared(
    catalog: SharedCatalog,
    products: SharedProductRegistry,
) -> Arc<dyn EffectivePermissionsResolver> {
    Arc::new(ShellEffectivePermissions { catalog, products })
}
