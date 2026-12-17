use forge_admin_runtime::MenuSeed;
use forge_module_system::{apply_menu_seeds, SharedCatalog};
use forge_seed::{report, SeedContext, SeedFuture, SeedReport, Seeder};

pub struct MenusSeeder {
    pub catalog: SharedCatalog,
    pub menus: Vec<MenuSeed>,
    pub active_owner_ids: Vec<String>,
}

impl Seeder for MenusSeeder {
    fn id(&self) -> &'static str {
        "forge.module.system.menus"
    }

    fn version(&self) -> u64 {
        // v10: AI overview path `/system/infra/ai/overview` (avoid ProLayout prefix clash).
        // v11: RBAC v2 menu button nodes (page/button grants per menu).
        // v12: commerce bundle menus (distribution / mall / CMS / affiliate).
        // v13: flat app nav — drop forge.app.* roots.
        // v14: runtime product catalog menu (`system.products`).
        // v15: empty-role grant is product-capped (no blanket all-menus write).
        15
    }

    fn order(&self) -> i32 {
        10
    }

    fn checksum(&self) -> &str {
        "v15-product-capped-empty-role-grant"
    }

    fn run<'a>(&'a self, _ctx: &'a SeedContext) -> SeedFuture<'a, SeedReport> {
        Box::pin(async move {
            let sync = apply_menu_seeds(self.catalog.as_ref(), &self.active_owner_ids, &self.menus)
                .await
                .map_err(|e| forge_seed::SeedError::RunFailed {
                    id: self.id().into(),
                    message: e,
                })?;
            let granted = self
                .catalog
                .grant_all_enabled_menus_to_empty_roles()
                .await
                .map_err(|e| forge_seed::SeedError::RunFailed {
                    id: self.id().into(),
                    message: e,
                })?;
            Ok(report(sync.upserted + granted, sync.deleted))
        })
    }
}
