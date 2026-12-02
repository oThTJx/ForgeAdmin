//! `forge doctor` — actionable environment diagnostics.

use crate::error::{CliError, CliResult};
use std::env;
use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    pub code: String,
    pub ok: bool,
    pub message: String,
    pub hint: String,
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
