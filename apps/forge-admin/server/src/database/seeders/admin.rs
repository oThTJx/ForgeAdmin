use crate::seed::seed_admin;
use forge_module_system::{SharedCatalog, SharedNotifications};
use forge_auth::{PasswordHasher, UserDirectory};
use forge_seed::{report, SeedContext, SeedFuture, SeedReport, Seeder};
use std::sync::Arc;

pub struct AdminSeeder {
    pub password: String,
    pub users: Arc<dyn UserDirectory>,
    pub catalog: SharedCatalog,
    pub hasher: Arc<dyn PasswordHasher>,
    pub notifications: SharedNotifications,
}

impl Seeder for AdminSeeder {
    fn id(&self) -> &'static str {
        "forge.host.admin"
    }

    fn version(&self) -> u64 {
        1
    }

    fn order(&self) -> i32 {
        20
    }

    fn checksum(&self) -> &str {
        "v1-admin-role-dept-user-welcome"
    }

    fn run<'a>(&'a self, _ctx: &'a SeedContext) -> SeedFuture<'a, SeedReport> {
        Box::pin(async move {
            seed_admin(
                self.users.as_ref(),
                self.catalog.as_ref(),
                self.hasher.as_ref(),
                &self.password,
                Some(self.notifications.as_ref()),
            )
            .await
            .map_err(|e| forge_seed::SeedError::RunFailed {
                id: self.id().into(),
                message: e,
            })?;
            Ok(report(1, 0))
        })
    }
}
