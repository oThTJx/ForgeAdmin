//! Smallest consumer app: Kernel only — no Web / Admin / Agent (ADR-004 / ADR-025).

use forge_kernel::config::{load_from_str, ConfigError, Validate};
use forge_kernel::context::ExecutionContext;
use forge_kernel::core::ModuleId;
use forge_kernel::lifecycle::ApplicationState;
use forge_kernel::module::{
    Module, ModuleAppBuilder, ModuleDescriptor, ModuleInitContext, ModuleResult,
    ModuleShutdownContext,
};
use serde::Deserialize;
use std::future::Future;
use std::pin::Pin;

#[derive(Debug, Deserialize)]
struct AppConfig {
    app: AppSection,
}

#[derive(Debug, Deserialize)]
struct AppSection {
    name: String,
}

impl Validate for AppConfig {
    fn validate(&self) -> forge_kernel::config::ConfigResult<()> {
        if self.app.name.is_empty() {
            return Err(ConfigError::Validation("app.name empty".into()));
        }
        Ok(())
    }
}

struct AppModule;

impl Module for AppModule {
    fn descriptor(&self) -> ModuleDescriptor {
        ModuleDescriptor::new(ModuleId::new("app.main"))
    }

    fn initialize<'a>(
        &'a self,
        _ctx: &'a ModuleInitContext,
    ) -> Pin<Box<dyn Future<Output = ModuleResult<()>> + Send + 'a>> {
        Box::pin(async { Ok(()) })
    }

    fn shutdown<'a>(
        &'a self,
        _ctx: &'a ModuleShutdownContext,
    ) -> Pin<Box<dyn Future<Output = ModuleResult<()>> + Send + 'a>> {
        Box::pin(async { Ok(()) })
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let cfg: AppConfig = load_from_str(
        r#"
        [app]
        name = "minimal-kernel"
        "#,
    )?;

    let exec = ExecutionContext::new();
    assert!(!exec.is_cancelled());

    let mut app = ModuleAppBuilder::new().module(AppModule).build()?;

    app.start().await?;
    assert_eq!(app.state(), ApplicationState::Running);

    println!("running app={} exec={}", cfg.app.name, exec.execution_id.0);

    app.shutdown().await?;
    assert_eq!(app.state(), ApplicationState::Stopped);
    Ok(())
}
