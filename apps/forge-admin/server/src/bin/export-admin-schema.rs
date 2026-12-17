//! Offline Admin schema export for shells / codegen.
//!
//! ```text
//! cargo run -p forge-admin-server --bin export-admin-schema --features module-ai -- apps/forge-admin/web/src/spec/admin-schema.json
//! ```
//!
//! Include every Cargo feature that contributes Admin resources in the product
//! surface you are exporting (at least `module-ai` for the committed schema).

use forge_admin_runtime::export_admin_schema_for_sku;
use forge_admin_server::{
    collect_host_admin_resources, collect_host_ui_slots, compiled_features, module_registry,
};
use std::env;
use std::path::PathBuf;
use std::process::ExitCode;

fn main() -> ExitCode {
    let path = env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("apps/forge-admin/web/src/spec/admin-schema.json"));
    let resources = collect_host_admin_resources();
    let slots = collect_host_ui_slots();
    // SKU signal for build-time page activation (ADR-034): what this binary
    // compiled, from the generated module registry and Cargo feature set.
    let compiled_modules: Vec<String> = module_registry::ids()
        .into_iter()
        .map(str::to_string)
        .collect();
    let sku_features: Vec<String> = compiled_features()
        .iter()
        .map(|feature| (*feature).to_string())
        .collect();
    match export_admin_schema_for_sku(&path, &resources, &slots, &compiled_modules, &sku_features) {
        Ok(()) => {
            eprintln!(
                "wrote {} resource(s), {} slot(s), {} compiled module(s), {} feature(s) to {}",
                resources.len(),
                slots.len(),
                compiled_modules.len(),
                sku_features.len(),
                path.display()
            );
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("export-admin-schema failed: {e}");
            ExitCode::FAILURE
        }
    }
}
