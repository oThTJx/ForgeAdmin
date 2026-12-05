//! `forge doctor` — actionable environment diagnostics.

use crate::error::{CliError, CliResult};
use std::env;
use std::path::PathBuf;

/// Frozen doctor / authoring diagnostic codes (Plan 4C + Plan 3B Task 5).
/// Human text stays in `hint` / `message` — never treat prose as the machine code.
pub mod codes {
    pub const CONTRACT_VERSION: &str = "CONTRACT_VERSION";
    pub const FEATURE_MISSING: &str = "FEATURE_MISSING";
    pub const STARTUP_DI: &str = "STARTUP_DI";
    pub const RUNTIME_DOWN: &str = "RUNTIME_DOWN";
    pub const CAPABILITY_MISSING: &str = "CAPABILITY_MISSING";
    pub const OWNERSHIP_CONFLICT: &str = "OWNERSHIP_CONFLICT";
    pub const BAD_DESCRIPTOR: &str = "BAD_DESCRIPTOR";
    pub const SEAM_MISSING: &str = "SEAM_MISSING";
    pub const PROJECTION_MISMATCH: &str = "PROJECTION_MISMATCH";
}

/// Machine-readable doctor row (stable code + owner path).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DoctorReport {
    pub code: String,
    pub owner: String,
    pub path: String,
    pub hint: String,
}

impl DoctorReport {
    pub fn new(
        code: impl Into<String>,
        owner: impl Into<String>,
        path: impl Into<String>,
        hint: impl Into<String>,
    ) -> Self {
        Self {
            code: code.into(),
            owner: owner.into(),
            path: path.into(),
            hint: hint.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    pub code: String,
    pub ok: bool,
    pub message: String,
    pub hint: String,
}

/// Classify a failure string into a frozen [`DoctorReport`].
pub fn classify_failure(raw: &str, path: impl Into<String>) -> DoctorReport {
    let lower = raw.to_ascii_lowercase();
    let path = path.into();
    if lower.contains("descriptor")
        && (lower.contains("invalid")
            || lower.contains("bad")
            || lower.contains("malformed")
            || lower.contains("unknown field")
            || lower.contains("build failed"))
    {
        return DoctorReport::new(
            codes::BAD_DESCRIPTOR,
            "module",
            path,
            "Fix Module::descriptor / CapabilityDescriptor builder errors; unknown fields fail closed",
        );
    }
    if lower.contains("duplicate")
        && (lower.contains("owner")
            || lower.contains("ownership")
            || lower.contains("capability id")
            || lower.contains("module id")
            || lower.contains("resource_id"))
    {
        return DoctorReport::new(
            codes::OWNERSHIP_CONFLICT,
            "module",
            path,
            "Resolve duplicate ownership; one Module owns each capability/resource id",
        );
    }
    if (lower.contains("capability")
        && (lower.contains("missing")
            || lower.contains("not found")
            || lower.contains("required")))
        || lower.contains("unknown capability")
    {
        return DoctorReport::new(
            codes::CAPABILITY_MISSING,
            "compose",
            path,
            "Contribute a CapabilityBinding or remove the required capability id from the profile",
        );
    }
    if lower.contains("seam")
        && (lower.contains("missing")
            || lower.contains("unsatisfied")
            || lower.contains("requires")
            || lower.contains("preflight"))
    {
        return DoctorReport::new(
            codes::SEAM_MISSING,
            "compose",
            path,
            "Satisfy Seam requires via another Module provides, or drop the requirement",
        );
    }
    if lower.contains("projection")
        && (lower.contains("mismatch")
            || lower.contains("conflict")
            || lower.contains("unsupported")
            || lower.contains("missing"))
    {
        return DoctorReport::new(
            codes::PROJECTION_MISMATCH,
            "projection",
            path,
            "Align Admin/Agent projection with the catalog binding; do not re-declare schema/policy",
        );
    }
    if lower.contains("unsupported major")
        || lower.contains("contract version")
        || lower.contains("format_version")
        || lower.contains("incompatible major")
    {
        return DoctorReport::new(
            codes::CONTRACT_VERSION,
            "contracts",
            path,
            "Bump or migrate the contract major; unsupported majors fail closed",
        );
    }
    if (lower.contains("feature")
        && (lower.contains("missing")
            || lower.contains("disabled")
            || lower.contains("not enabled")
            || lower.contains("omission")))
        || lower.contains("cargo feature")
    {
        return DoctorReport::new(
            codes::FEATURE_MISSING,
            "profile",
            path,
            "Enable the matching Cargo feature for the Profile module, or remove it from the profile",
        );
    }
    if lower.contains("di")
        || lower.contains("servicebag")
        || lower.contains("container")
        || lower.contains("missing binding")
        || lower.contains("not registered")
    {
        return DoctorReport::new(
            codes::STARTUP_DI,
            "host",
            path,
            "Fix Module DI bindings before start(); Shared* must be bound once on ModuleRegistration",
        );
    }
    DoctorReport::new(
        codes::RUNTIME_DOWN,
        "runtime",
        path,
        "Inspect process logs; ensure database/queue listeners are reachable",
    )
}

pub fn collect_diagnostics(cwd: PathBuf) -> Vec<Diagnostic> {
    let mut out = Vec::new();

    let cargo = which("cargo");
    out.push(Diagnostic {
        code: "cargo".into(),
        ok: cargo.is_some(),
        message: if cargo.is_some() {
            "cargo is on PATH".into()
        } else {
            "cargo not found".into()
        },
        hint: "Install Rust via https://rustup.rs and ensure ~/.cargo/bin is on PATH".into(),
    });

    let workspace = crate::workspace::find_workspace_root(&cwd);
    out.push(Diagnostic {
        code: "workspace".into(),
        ok: workspace.is_some(),
        message: match &workspace {
            Some(p) => format!("workspace root: {}", p.display()),
            None => "Forge workspace Cargo.toml not found from cwd".into(),
        },
        hint: "Run forge from inside the Forge monorepo (or set --out for standalone scaffolds)"
            .into(),
    });

    let db = env::var("FORGE_DATABASE_URL").ok();
    out.push(Diagnostic {
        code: "database_url".into(),
        ok: db.as_ref().is_some_and(|s| !s.is_empty()),
        message: if db.is_some() {
            "FORGE_DATABASE_URL is set".into()
        } else {
            "FORGE_DATABASE_URL is unset (Postgres suites will stay ignored)".into()
        },
        hint:
            "Export FORGE_DATABASE_URL=postgres://user:pass@127.0.0.1:5432/forge for migrate/pg tests"
                .into(),
    });

    out
}

pub fn run() -> CliResult<()> {
    let cwd = env::current_dir().map_err(|e| CliError::Operational(e.to_string()))?;
    let diags = collect_diagnostics(cwd);
    for d in &diags {
        let mark = if d.ok { "ok" } else { "!!" };
        println!("[{mark}] {}: {}", d.code, d.message);
        if !d.ok {
            println!("     hint: {}", d.hint);
        }
    }
    if diags.iter().any(|d| d.code == "cargo" && !d.ok) {
        return Err(CliError::Operational("doctor found blocking issues".into()));
    }
    Ok(())
}

fn which(bin: &str) -> Option<PathBuf> {
    let path = env::var_os("PATH")?;
    for dir in env::split_paths(&path) {
        let candidate = dir.join(bin);
        if candidate.is_file() {
            return Some(candidate);
        }
        #[cfg(windows)]
        {
            let exe = dir.join(format!("{bin}.exe"));
            if exe.is_file() {
                return Some(exe);
            }
        }
    }
    None
}
