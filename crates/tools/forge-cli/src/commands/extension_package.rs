//! `forge extension package <path>` — build a validated extension package.

use crate::error::{CliError, CliResult};
use forge_extension_testkit::{package_extension, ExtensionHarness};
use std::fs;
use std::path::Path;

pub fn run(path: &str) -> CliResult<()> {
    if path.trim().is_empty() {
        return Err(CliError::Usage(
            "usage: forge extension package <path>".into(),
        ));
    }
    let root = Path::new(path);
    let package = package_extension(root).map_err(|e| match e {
        forge_extension_testkit::HarnessError::Failed { code, detail }
            if code == "checksum_mismatch" =>
        {
            CliError::IncompatibleState(format!("{code}: {detail}"))
        }
        other => CliError::Validation(other.to_string()),
    })?;

    let harness = ExtensionHarness::new(package.manifest.clone());
    harness
        .manifest_valid()
        .map_err(|e| CliError::Validation(e.to_string()))?;

    let out = root.join("extension.package.json");
    let body = serde_json::json!({
        "checksum": package.checksum,
        "files": package.files,
        "artifact": package.artifact,
    });
    fs::write(&out, format!("{}\n", serde_json::to_string_pretty(&body).unwrap()))
        .map_err(|e| CliError::Operational(e.to_string()))?;
    fs::write(root.join("CHECKSUM"), format!("{}\n", package.checksum))
        .map_err(|e| CliError::Operational(e.to_string()))?;
    println!(
        "packaged {} (checksum {})",
        out.display(),
        package.checksum
    );
    Ok(())
}
