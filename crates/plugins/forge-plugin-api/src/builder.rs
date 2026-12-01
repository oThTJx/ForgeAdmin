//! Plugin-aware module app builder with preflight before side effects.

use crate::contribution::ContributionDescriptor;
use crate::manifest::PluginManifest;
use crate::preflight::{PluginPreflight, PreflightError};
use crate::AdminPluginBag;
use forge_contracts::{PlatformVersion, PLATFORM_API_VERSION};
use forge_kernel::module::{Module, ModuleApp, ModuleAppBuilder as KernelModuleAppBuilder, ModuleError, ModuleResult};
use std::sync::Arc;
use thiserror::Error;

/// Plugin module: kernel [`Module`] plus declarative manifest metadata.
pub trait PluginModule: Module {
    fn manifest(&self) -> PluginManifest;
    fn descriptors(&self) -> Vec<ContributionDescriptor>;
}

#[derive(Default)]
pub struct PluginCatalog {
    entries: Vec<(PluginManifest, Vec<ContributionDescriptor>, Arc<dyn Module>)>,
}

impl std::fmt::Debug for PluginCatalog {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PluginCatalog")
            .field(
                "entries",
                &self
                    .entries
                    .iter()
                    .map(|(m, d, _)| (m.id.as_str(), d.len()))
                    .collect::<Vec<_>>(),
            )
            .finish()
    }
}

impl PluginCatalog {
    pub fn push(
        &mut self,
        manifest: PluginManifest,
        descriptors: Vec<ContributionDescriptor>,
        module: Arc<dyn Module>,
    ) {
        self.entries.push((manifest, descriptors, module));
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[derive(Debug, Error)]
pub enum PluginBuildError {
    #[error(transparent)]
    Preflight(#[from] PreflightError),
    #[error(transparent)]
    Module(#[from] ModuleError),
}

pub type PluginBuildResult<T> = Result<T, PluginBuildError>;

/// Drop-in builder that runs plugin preflight before `Module::register`.
pub struct ModuleAppBuilder {
    modules: Vec<Arc<dyn Module>>,
    catalog: PluginCatalog,
    platform_version: PlatformVersion,
}

impl ModuleAppBuilder {
    pub fn new() -> Self {
        Self {
            modules: Vec::new(),
            catalog: PluginCatalog::default(),
            platform_version: PLATFORM_API_VERSION,
        }
    }

    pub fn with_platform_version(mut self, version: PlatformVersion) -> Self {
        self.platform_version = version;
        self
    }

    pub fn module(mut self, module: impl Module) -> Self {
        self.modules.push(Arc::new(module));
        self
    }

    pub fn module_arc(mut self, module: Arc<dyn Module>) -> Self {
        self.modules.push(module);
        self
    }

    pub fn plugin(mut self, plugin: impl PluginModule + 'static) -> Self {
        let manifest = plugin.manifest();
        let descriptors = plugin.descriptors();
        let module: Arc<dyn Module> = Arc::new(plugin);
        self.catalog
            .push(manifest, descriptors, module.clone());
        self.modules.push(module);
        self
    }

    pub fn build(self) -> PluginBuildResult<ModuleApp> {
        let mut preflight = PluginPreflight::new(self.platform_version);
        let declared: Vec<(String, Vec<ContributionDescriptor>)> = self
            .catalog
            .entries
            .iter()
            .map(|(m, d, _)| (m.id.as_str().to_string(), d.clone()))
            .collect();

        for (manifest, descriptors, _) in &self.catalog.entries {
            preflight.register(manifest.clone(), descriptors.clone())?;
        }
        if !self.catalog.is_empty() {
            let _report = preflight.validate()?;
        }

        let app = KernelModuleAppBuilder::new()
            .module_arc_many(self.modules)
            .build()?;

        if !declared.is_empty() {
            verify_contribution_match(&app, &declared)?;
        }

        Ok(app)
    }
}

impl Default for ModuleAppBuilder {
    fn default() -> Self {
        Self::new()
    }
}

trait ModuleAppBuilderExt {
    fn module_arc_many(self, modules: Vec<Arc<dyn Module>>) -> Self;
}

impl ModuleAppBuilderExt for KernelModuleAppBuilder {
    fn module_arc_many(mut self, modules: Vec<Arc<dyn Module>>) -> Self {
        for m in modules {
            self = self.module_arc(m);
        }
        self
    }
}

fn verify_contribution_match(
    app: &ModuleApp,
    declared: &[(String, Vec<ContributionDescriptor>)],
) -> Result<(), PreflightError> {
    let Some(bag) = app.contributions().get::<AdminPluginBag>() else {
        // No bag means plugins did not contribute — only valid when nothing declared.
        for (_id, desc) in declared {
            if !desc.is_empty() {
                return Err(PreflightError::ContributionMismatch {
                    plugin: "unknown".into(),
                    detail: "AdminPluginBag missing after registration".into(),
                });
            }
        }
        return Ok(());
    };

    let actual = bag.contribution_descriptors();
    for (plugin_id, expected) in declared {
        let mut expected_keys: Vec<String> = expected.iter().map(|d| d.conflict_key()).collect();
        expected_keys.sort();
        let mut actual_keys: Vec<String> = actual
            .iter()
            .filter(|d| d.owner.as_str() == plugin_id)
            .map(|d| d.conflict_key())
            .collect();
        actual_keys.sort();
        if expected_keys != actual_keys {
            return Err(PreflightError::ContributionMismatch {
                plugin: plugin_id.clone(),
                detail: format!("declared={expected_keys:?} actual={actual_keys:?}"),
            });
        }
    }
    Ok(())
}

/// Map plugin build failures into kernel [`ModuleResult`] for hosts that prefer it.
pub fn into_module_result<T>(result: PluginBuildResult<T>) -> ModuleResult<T> {
    result.map_err(|e| ModuleError::Message(e.to_string()))
}
