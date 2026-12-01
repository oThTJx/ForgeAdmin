//! Compile-time admin plugin contract (multi-project reusable).
//!
//! Plugins implement [`forge_kernel::module::Module`] and merge into a single
//! [`AdminPluginBag`] via [`merge_admin_bag`] so multiple modules never hit
//! `DuplicateContribution` on the same TypeId.

pub mod builder;
pub mod contribution;
pub mod manifest;
pub mod preflight;

use forge_admin_runtime::ResourceDataProvider;
use forge_kernel::module::{ModuleRegistrar, ModuleResult};
use forge_web::{Router, WebError};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::Arc;

pub use builder::{
    into_module_result, ModuleAppBuilder, PluginBuildError, PluginBuildResult, PluginCatalog,
    PluginModule,
};
pub use contribution::{normalize_route_path, ContributionDescriptor, ContributionKind};
pub use forge_admin_runtime::{AuditEntry, AuditFilter, AuditSink, ResourceDefinition};
pub use manifest::{
    ApiVersionRange, ManifestError, PluginDependency, PluginId, PluginKind, PluginManifest,
    PLUGIN_MANIFEST_SCHEMA_VERSION,
};
pub use preflight::{PluginPreflight, PreflightError, PreflightReport};

/// Audit sink bound in host DI so plugin write routes can record entries.
pub type SharedAudit = Arc<dyn AuditSink>;

/// Append one audit row from a plugin route; a failure fails the request.
pub async fn append_audit(
    sink: &dyn AuditSink,
    actor_user_id: Option<&str>,
    resource_id: &str,
    record_id: Option<&str>,
    action: &str,
    before: Option<serde_json::Value>,
    after: Option<serde_json::Value>,
) -> Result<(), WebError> {
    sink.append(AuditEntry::new(
        actor_user_id.map(str::to_string),
        resource_id,
        record_id.map(str::to_string),
        action,
        before,
        after,
    ))
    .await
    .map_err(WebError::Internal)
}

/// Build a per-locale title map (`zh-CN`, `en-US`).
pub fn i18n_map(zh: impl Into<String>, en: impl Into<String>) -> BTreeMap<String, String> {
    let mut m = BTreeMap::new();
    m.insert("zh-CN".into(), zh.into());
    m.insert("en-US".into(), en.into());
    m
}

/// Menu / button seed contributed by a plugin (persisted by system plugin).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MenuSeed {
    pub id: String,
    pub parent_id: Option<String>,
    pub title: String,
    /// Per-locale titles; falls back to `title` when the locale is missing.
    #[serde(default)]
    pub title_i18n: BTreeMap<String, String>,
    /// Route path for menu items (optional for dirs/buttons).
    pub path: Option<String>,
    /// Frontend component registry key (authority for page wiring).
    pub component_key: Option<String>,
    pub permission: Option<String>,
    /// `dir` | `menu` | `button`
    pub menu_type: String,
    pub sort: i32,
    pub plugin_id: String,
}

/// SQL fragment applied by the host in plugin-id order.
#[derive(Debug, Clone)]
pub struct MigrationFragment {
    pub plugin_id: String,
    pub version: i64,
    pub name: String,
    pub sql: &'static str,
}

/// Resource + provider pair registered onto [`forge_admin_runtime::AdminRuntime`] by the host.
pub struct ResourceContribution {
    pub definition: ResourceDefinition,
    pub provider: Arc<dyn ResourceDataProvider>,
}

/// Single mergeable contribution bag   one TypeId for all admin plugins.
#[derive(Default)]
pub struct AdminPluginBag {
    pub routes: Router,
    pub resources: Vec<ResourceContribution>,
    /// Definitions for routes that are audited but not served by AdminRuntime.
    pub audit_resources: Vec<ResourceDefinition>,
    pub permission_codes: Vec<String>,
    pub menu_seeds: Vec<MenuSeed>,
    pub migrations: Vec<MigrationFragment>,
    /// Explicit contribution descriptors recorded during `register` for mismatch checks.
    contributions: Vec<ContributionDescriptor>,
}

impl AdminPluginBag {
    pub fn merge_router(&mut self, router: Router) {
        let taken = std::mem::take(&mut self.routes);
        self.routes = taken.merge(router);
    }

    pub fn push_resource(
        &mut self,
        definition: ResourceDefinition,
        provider: Arc<dyn ResourceDataProvider>,
    ) {
        self.resources.push(ResourceContribution {
            definition,
            provider,
        });
    }

    pub fn push_audit_resource(&mut self, definition: ResourceDefinition) {
        self.audit_resources.push(definition);
    }

    pub fn push_permissions(&mut self, codes: impl IntoIterator<Item = impl Into<String>>) {
        for c in codes {
            let s = c.into();
            if !self.permission_codes.iter().any(|p| p == &s) {
                self.permission_codes.push(s);
            }
        }
    }

    pub fn push_menus(&mut self, menus: impl IntoIterator<Item = MenuSeed>) {
        self.menu_seeds.extend(menus);
    }

    pub fn push_migration(&mut self, frag: MigrationFragment) {
        self.migrations.push(frag);
    }

    pub fn push_contribution(&mut self, descriptor: ContributionDescriptor) {
        self.contributions.push(descriptor);
    }

    pub fn record_contributions(
        &mut self,
        descriptors: impl IntoIterator<Item = ContributionDescriptor>,
    ) {
        self.contributions.extend(descriptors);
    }

    pub fn contribution_descriptors(&self) -> Vec<ContributionDescriptor> {
        self.contributions.clone()
    }

    /// Stable order: by plugin_id then version.
    pub fn sorted_migrations(&self) -> Vec<&MigrationFragment> {
        let mut v: Vec<_> = self.migrations.iter().collect();
        v.sort_by(|a, b| {
            a.plugin_id
                .cmp(&b.plugin_id)
                .then(a.version.cmp(&b.version))
        });
        v
    }
}

/// Insert-or-merge the shared [`AdminPluginBag`].
pub fn merge_admin_bag(
    registrar: &mut ModuleRegistrar<'_>,
    merge: impl FnOnce(&mut AdminPluginBag),
) -> ModuleResult<()> {
    let contribs = registrar.contributions();
    if contribs.get::<AdminPluginBag>().is_none() {
        contribs.insert(AdminPluginBag::default())?;
    }
    let bag = contribs
        .get_mut::<AdminPluginBag>()
        .expect("AdminPluginBag present after insert");
    merge(bag);
    Ok(())
}

/// Take the bag from a built [`forge_kernel::module::ModuleApp`] contributions registry.
pub fn take_admin_bag(
    contributions: &mut forge_kernel::module::ContributionRegistry,
) -> Option<AdminPluginBag> {
    contributions.take::<AdminPluginBag>()
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_kernel::module::{
        Module, ModuleAppBuilder, ModuleDescriptor, ModuleInitContext, ModuleResult,
        ModuleShutdownContext,
    };
    use std::future::Future;
    use std::pin::Pin;

    struct PluginA;
    struct PluginB;

    fn noop_init<'a>(
        _ctx: &'a ModuleInitContext,
    ) -> Pin<Box<dyn Future<Output = ModuleResult<()>> + Send + 'a>> {
        Box::pin(async { Ok(()) })
    }

    fn noop_shutdown<'a>(
        _ctx: &'a ModuleShutdownContext,
    ) -> Pin<Box<dyn Future<Output = ModuleResult<()>> + Send + 'a>> {
        Box::pin(async { Ok(()) })
    }

    impl Module for PluginA {
        fn descriptor(&self) -> ModuleDescriptor {
            ModuleDescriptor::new("plugin.a")
        }
        fn register(
            &self,
            registrar: &mut forge_kernel::module::ModuleRegistrar<'_>,
        ) -> ModuleResult<()> {
            merge_admin_bag(registrar, |bag| {
                bag.push_permissions(["a.read"]);
                bag.merge_router(Router::new().get(
                    "/a",
                    forge_web::HandlerFn::new(|| async {
                        forge_web::Json(serde_json::json!({"ok":"a"}))
                    }),
                ));
            })
        }
        fn initialize<'a>(
            &'a self,
            ctx: &'a ModuleInitContext,
        ) -> Pin<Box<dyn Future<Output = ModuleResult<()>> + Send + 'a>> {
            noop_init(ctx)
        }
        fn shutdown<'a>(
            &'a self,
            ctx: &'a ModuleShutdownContext,
        ) -> Pin<Box<dyn Future<Output = ModuleResult<()>> + Send + 'a>> {
            noop_shutdown(ctx)
        }
    }

    impl Module for PluginB {
        fn descriptor(&self) -> ModuleDescriptor {
            ModuleDescriptor::new("plugin.b")
        }
        fn register(
            &self,
            registrar: &mut forge_kernel::module::ModuleRegistrar<'_>,
        ) -> ModuleResult<()> {
            merge_admin_bag(registrar, |bag| {
                bag.push_permissions(["b.read"]);
                bag.push_menus([MenuSeed {
                    id: "b".into(),
                    parent_id: None,
                    title: "B".into(),
                    title_i18n: Default::default(),
                    path: Some("/b".into()),
                    component_key: Some("b".into()),
                    permission: Some("b.read".into()),
                    menu_type: "menu".into(),
                    sort: 1,
                    plugin_id: "plugin.b".into(),
                }]);
            })
        }
        fn initialize<'a>(
            &'a self,
            ctx: &'a ModuleInitContext,
        ) -> Pin<Box<dyn Future<Output = ModuleResult<()>> + Send + 'a>> {
            noop_init(ctx)
        }
        fn shutdown<'a>(
            &'a self,
            ctx: &'a ModuleShutdownContext,
        ) -> Pin<Box<dyn Future<Output = ModuleResult<()>> + Send + 'a>> {
            noop_shutdown(ctx)
        }
    }

    #[test]
    fn two_plugins_merge_one_bag_without_duplicate() {
        let app = ModuleAppBuilder::new()
            .module(PluginA)
            .module(PluginB)
            .build()
            .expect("build");
        let bag = app.contributions().get::<AdminPluginBag>().expect("bag");
        assert!(bag.permission_codes.iter().any(|p| p == "a.read"));
        assert!(bag.permission_codes.iter().any(|p| p == "b.read"));
        assert_eq!(bag.menu_seeds.len(), 1);
        assert!(!bag.routes.routes().is_empty());
    }
}
