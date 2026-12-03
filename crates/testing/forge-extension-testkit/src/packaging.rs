//! Extension packaging: manifest + schema + migrations + checksums + docs.

use crate::{HarnessError, HarnessResult};
use forge_extension_api::ExtensionManifest;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ExtensionPackage {
    pub manifest: ExtensionManifest,
    pub checksum: String,
    pub artifact: Value,
    pub files: Vec<String>,
}

/// Build a package from an on-disk extension directory.
///
/// Required files:
/// - `extension.manifest.json`
/// - `LICENSE` (or `LICENSE.md`)
///
/// Optional:
/// - `admin-schema.json`
/// - `migrations/**`
/// - `README.md`
/// - `CHECKSUM` (expected package checksum; must match when present)
pub fn package_extension(path: impl AsRef<Path>) -> HarnessResult<ExtensionPackage> {
    let root = path.as_ref();
    if !root.is_dir() {
        return Err(HarnessError::failed(
            "package_path",
            format!("not a directory: {}", root.display()),
        ));
    }

    let manifest_path = root.join("extension.manifest.json");
    let raw = fs::read_to_string(&manifest_path).map_err(|e| {
        HarnessError::failed(
            "missing_manifest",
            format!("missing extension.manifest.json: {e}"),
        )
    })?;
    let manifest: ExtensionManifest = serde_json::from_str(&raw).map_err(|e| {
        HarnessError::failed("invalid_manifest", format!("manifest parse error: {e}"))
    })?;
    manifest
        .validate()
        .map_err(|e| HarnessError::failed("invalid_manifest", format!("manifest validate: {e}")))?;

    let mut files = vec!["extension.manifest.json".to_string()];
    let mut artifact = serde_json::Map::new();
    artifact.insert(
        "manifest".into(),
        serde_json::to_value(&manifest)
            .map_err(|e| HarnessError::failed("serialize", e.to_string()))?,
    );

    let license = find_license(root)
        .ok_or_else(|| HarnessError::failed("missing_license", "LICENSE or LICENSE.md required"))?;
    files.push(rel(root, &license)?);
    artifact.insert(
        "license".into(),
        Value::String(
            fs::read_to_string(&license)
                .map_err(|e| HarnessError::failed("license_io", e.to_string()))?,
        ),
    );

    if let Some(schema) = optional_file(root, "admin-schema.json") {
        files.push("admin-schema.json".into());
        let text = fs::read_to_string(&schema)
            .map_err(|e| HarnessError::failed("schema_io", e.to_string()))?;
        let value: Value = serde_json::from_str(&text)
            .map_err(|e| HarnessError::failed("schema_json", e.to_string()))?;
        artifact.insert("admin_schema".into(), value);
    }

    let migrations_dir = root.join("migrations");
    if migrations_dir.is_dir() {
        let mut migs = Vec::new();
        let mut entries: Vec<PathBuf> = fs::read_dir(&migrations_dir)
            .map_err(|e| HarnessError::failed("migrations_io", e.to_string()))?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.is_file())
            .collect();
        entries.sort();
        for path in entries {
            let name = path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("unknown")
                .to_string();
            let sql = fs::read_to_string(&path)
                .map_err(|e| HarnessError::failed("migrations_io", e.to_string()))?;
            files.push(format!("migrations/{name}"));
            migs.push(serde_json::json!({ "name": name, "sql": sql }));
        }
        artifact.insert("migrations".into(), Value::Array(migs));
    }

    if let Some(readme) = optional_file(root, "README.md") {
        files.push("README.md".into());
        artifact.insert(
            "readme".into(),
            Value::String(
                fs::read_to_string(&readme)
                    .map_err(|e| HarnessError::failed("readme_io", e.to_string()))?,
            ),
        );
    }

    files.sort();
    let body = Value::Object(artifact.clone());
    let checksum = checksum_of(&body);

    if let Some(expected_path) = optional_file(root, "CHECKSUM") {
        let expected = fs::read_to_string(&expected_path)
            .map_err(|e| HarnessError::failed("checksum_io", e.to_string()))?
            .trim()
            .to_string();
        if expected != checksum {
            return Err(HarnessError::failed(
                "checksum_mismatch",
                format!("expected {expected}, got {checksum}"),
            ));
        }
        files.push("CHECKSUM".into());
    }

    Ok(ExtensionPackage {
        manifest,
        checksum,
        artifact: Value::Object(artifact),
        files,
    })
}

fn find_license(root: &Path) -> Option<PathBuf> {
    for name in ["LICENSE", "LICENSE.md", "LICENSE.txt"] {
        let p = root.join(name);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

fn optional_file(root: &Path, name: &str) -> Option<PathBuf> {
    let p = root.join(name);
    p.is_file().then_some(p)
}

fn rel(root: &Path, path: &Path) -> HarnessResult<String> {
    Ok(path
        .strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/"))
}

fn checksum_of(value: &Value) -> String {
    let bytes = serde_json::to_vec(value).unwrap_or_default();
    let mut hash: u64 = 0xcbf29ce484222325;
    for b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{hash:016x}")
}
