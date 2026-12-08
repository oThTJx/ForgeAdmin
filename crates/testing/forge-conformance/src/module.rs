//! Module / Seam / Contribution conformance (Plan 3B Task 1).
//!
//! Reuses Kernel topo + Compose seam preflight — no second descriptor parser.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use forge_assembly::{ContributedModule, ModuleContributions};
use forge_compose::{preflight_seams, ResolvedProfile};
use forge_kernel::module::{
    topological_order, Module, ModuleAppBuilder, ModuleDescriptor, ModuleError,
};

/// Input for [`assert_module_conformance`] / [`check_module_conformance`].
pub struct ModuleConformanceInput {
    pub modules: Vec<Arc<dyn ContributedModule>>,
    pub profiles: Vec<ResolvedProfile>,
    pub expected_capabilities: Vec<String>,
}

/// Structured failure from module conformance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModuleConformanceError {
    pub code: &'static str,
    pub message: String,
}

impl std::fmt::Display for ModuleConformanceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for ModuleConformanceError {}

pub const CODE_SEAM: &str = "MODULE_SEAM";
pub const CODE_CYCLE: &str = "MODULE_SEAM_CYCLE";
pub const CODE_CONTRIBUTION: &str = "MODULE_UNDECLARED_CONTRIBUTION";
pub const CODE_SHUTDOWN: &str = "MODULE_SHUTDOWN_LEAK";
pub const CODE_CAPABILITY: &str = "MODULE_CAPABILITY_MISSING";
pub const CODE_BUILD: &str = "MODULE_BUILD";

/// Non-panicking conformance check.
pub fn check_module_conformance(
    input: ModuleConformanceInput,
) -> Result<(), ModuleConformanceError> {
    let descriptors: Vec<ModuleDescriptor> = input.modules.iter().map(|m| m.descriptor()).collect();

    match topological_order(&descriptors) {
        Ok(_) => {}
        Err(ModuleError::DependencyCycle { chain }) => {
            return Err(ModuleConformanceError {
                code: CODE_CYCLE,
                message: chain,
            });
        }
        Err(ModuleError::MissingSeam { module, seam }) => {
            return Err(ModuleConformanceError {
                code: CODE_SEAM,
                message: format!("module `{module}` missing seam `{seam}`"),
            });
        }
        Err(e) => {
            return Err(ModuleConformanceError {
                code: CODE_BUILD,
                message: e.to_string(),
            });
        }
    }

    let by_id: BTreeMap<String, ModuleDescriptor> = descriptors
        .iter()
        .map(|d| (d.id.0.to_string(), d.clone()))
        .collect();

    for profile in &input.profiles {
        preflight_seams(profile, |id| by_id.get(id).cloned()).map_err(|e| {
            ModuleConformanceError {
                code: CODE_SEAM,
                message: e.to_string(),
            }
        })?;
    }

    let mut contributions = ModuleContributions::default();
    for module in &input.modules {
        contributions
            .merge(module.contribute().map_err(|e| ModuleConformanceError {
                code: CODE_BUILD,
                message: e.to_string(),
            })?)
            .map_err(|e| ModuleConformanceError {
                code: CODE_CONTRIBUTION,
                message: e.to_string(),
            })?;
    }
    contributions
        .validate()
        .map_err(|e| ModuleConformanceError {
            code: CODE_CONTRIBUTION,
            message: e.to_string(),
        })?;

    let mut builder = ModuleAppBuilder::new();
    for module in &input.modules {
        let contributed = Arc::clone(module);
        let lifecycle: Arc<dyn Module> = contributed;
        builder = builder.module_arc(lifecycle);
    }
    let mut app = builder.build().map_err(|e| ModuleConformanceError {
        code: CODE_BUILD,
        message: e.to_string(),
    })?;

    let has_jobs = !contributions.jobs.entries.is_empty();
    if has_jobs {
        let ok = descriptors.iter().any(|d| {
            d.provides
                .iter()
                .any(|s| s == "jobs.worker" || s.starts_with("jobs."))
        });
        if !ok {
            return Err(ModuleConformanceError {
                code: CODE_CONTRIBUTION,
                message: "JobHandlerContribution present without jobs.* seam on any module".into(),
            });
        }
    }

    if !input.expected_capabilities.is_empty() {
        let contributed: Vec<String> = contributions
            .capabilities
            .iter()
            .flat_map(|c| c.entries())
            .map(|e| e.binding.descriptor().id.clone())
            .collect();
        for expected in &input.expected_capabilities {
            if !contributed.iter().any(|id| id == expected) {
                return Err(ModuleConformanceError {
                    code: CODE_CAPABILITY,
                    message: format!("expected capability `{expected}` missing from contributions"),
                });
            }
        }
    }

    block_on(async {
        app.start().await.map_err(|e| ModuleConformanceError {
            code: CODE_BUILD,
            message: e.to_string(),
        })?;

        let report = app
            .shutdown_with_timeout(Duration::from_millis(200))
            .await
            .map_err(|e| ModuleConformanceError {
                code: CODE_SHUTDOWN,
                message: e.to_string(),
            })?;

        if report
            .failed_resources
            .iter()
            .any(|n| n.to_ascii_lowercase().contains("timed out"))
        {
            return Err(ModuleConformanceError {
                code: CODE_SHUTDOWN,
                message: format!("shutdown leak: {:?}", report.failed_resources),
            });
        }
        Ok(())
    })
}

/// Panic on conformance failure (plan surface).
pub fn assert_module_conformance(input: ModuleConformanceInput) {
    if let Err(e) = check_module_conformance(input) {
        panic!("module conformance failed: {e}");
    }
}

fn block_on<F, T>(fut: F) -> T
where
    F: std::future::Future<Output = T>,
{
    match tokio::runtime::Handle::try_current() {
        Ok(handle) => tokio::task::block_in_place(|| handle.block_on(fut)),
        Err(_) => tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime")
            .block_on(fut),
    }
}
