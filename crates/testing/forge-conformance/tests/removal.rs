//! Removal safety: non-CRUD Modules must not leave host-specific branches.
//!
//! Sample CRUD modules (orders/crm) may still have transitional OpenAPI/feature
//! hooks. Profile proof modules (health/worker) may appear only in the
//! generated module registry — never in host business wiring.

use std::fs;
use std::path::{Path, PathBuf};

fn server_src_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../apps/forge-admin/server/src")
        .canonicalize()
        .expect("resolve forge-admin server src")
}

fn collect_rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).expect("read_dir") {
        let entry = entry.expect("entry");
        let path = entry.path();
        if path.is_dir() {
            collect_rs_files(&path, out);
        } else if path.extension().and_then(|e| e.to_str()) == Some("rs") {
            out.push(path);
        }
    }
}

fn is_force_link_only(path: &Path) -> bool {
    matches!(
        path.file_name().and_then(|n| n.to_str()),
        Some("catalog.rs") | Some("module_registry.generated.rs")
    )
}

#[test]
fn non_crud_modules_leave_no_host_business_branches() {
    let root = server_src_root();
    let mut files = Vec::new();
    collect_rs_files(&root, &mut files);

    let banned = [
        "forge_module_health::",
        "forge_module_worker::",
        "forge.module.health",
        "forge.module.worker",
    ];

    let mut violations = Vec::new();
    for path in files {
        if is_force_link_only(&path) {
            if path.file_name().and_then(|name| name.to_str())
                == Some("module_registry.generated.rs")
            {
                continue;
            }
            // catalog / generated registry may force-link MODULE_ID.
            let text = fs::read_to_string(&path).expect("read catalog");
            for line in text.lines() {
                let trimmed = line.trim();
                if trimmed.starts_with("//") {
                    continue;
                }
                // Allow MODULE_ID force-link only.
                if (trimmed.contains("forge_module_health::")
                    || trimmed.contains("forge_module_worker::"))
                    && !trimmed.contains("MODULE_ID")
                {
                    violations.push(format!("{}: {trimmed}", path.display()));
                }
            }
            continue;
        }

        let text = fs::read_to_string(&path).expect("read");
        for (idx, line) in text.lines().enumerate() {
            let trimmed = line.trim();
            if trimmed.starts_with("//") {
                continue;
            }
            for needle in banned {
                if trimmed.contains(needle) {
                    violations.push(format!("{}:{}: {trimmed}", path.display(), idx + 1));
                }
            }
        }
    }

    assert!(
        violations.is_empty(),
        "non-CRUD modules must not have host-specific branches; found:\n{}",
        violations.join("\n")
    );
}
