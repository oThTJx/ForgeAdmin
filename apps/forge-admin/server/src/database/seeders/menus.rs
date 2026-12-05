use forge_admin_runtime::MenuSeed;
use forge_module_system::{apply_menu_seeds, SharedCatalog};
use forge_seed::{report, SeedContext, SeedFuture, SeedReport, Seeder};

pub struct MenusSeeder {
    pub catalog: SharedCatalog,
    pub menus: Vec<MenuSeed>,
}

impl Seeder for MenusSeeder {
    fn id(&self) -> &'static str {
        "forge.module.system.menus"
    }

    fn version(&self) -> u64 {
        // Bump when Module menu contributions grow (e.g. messaging inbox/campaigns).
        2
    }

    fn order(&self) -> i32 {
        10
    }

    fn checksum(&self) -> &str {
        "v2-messaging-menus"
    }

    fn run<'a>(&'a self, _ctx: &'a SeedContext) -> SeedFuture<'a, SeedReport> {
        Box::pin(async move {
            apply_menu_seeds(self.catalog.as_ref(), &self.menus)
                .await
                .map_err(|e| forge_seed::SeedError::RunFailed {
                    id: self.id().into(),
                    message: e,
                })?;
            for seed in &self.menus {
                let _ = self
                    .catalog
                    .backfill_menu_i18n(seed.id.clone(), seed.title_i18n.clone())
                    .await;
            }
            Ok(report(self.menus.len() as u64, 0))
        })
    }
}
