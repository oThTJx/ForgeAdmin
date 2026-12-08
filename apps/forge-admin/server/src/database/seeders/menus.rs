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
        // v9: full MenuSeed fields + sync_menu_seeds + role menu_ids backfill.
        9
    }

    fn order(&self) -> i32 {
        10
    }

    fn checksum(&self) -> &str {
        "v9-menu-presentation-sync"
    }

    fn run<'a>(&'a self, _ctx: &'a SeedContext) -> SeedFuture<'a, SeedReport> {
        Box::pin(async move {
            let sync = apply_menu_seeds(
                self.catalog.as_ref(),
                &self.active_owner_ids,
                &self.menus,
            )
            .await
            .map_err(|e| forge_seed::SeedError::RunFailed {
                id: self.id().into(),
                message: e,
            })?;
            let granted = self
                .catalog
                .grant_all_enabled_menus_to_empty_non_wildcard_roles()
                .await
                .map_err(|e| forge_seed::SeedError::RunFailed {
                    id: self.id().into(),
                    message: e,
                })?;
            Ok(report(sync.upserted + granted, sync.deleted))
        })
    }
}
