//! Forge Admin host binary — config/env failure reporting and process exit.

use forge_admin_server::{app, config, profile};
use forge_compose::HostKind;
use forge_kernel::runtime::ProcessRole;
use std::env;
use std::path::PathBuf;
use std::process;
use std::str::FromStr;

#[derive(Debug, Default)]
struct BootFlags {
    check_profile: bool,
    list_modules: bool,
    profile: Option<PathBuf>,
    bundles_dir: Option<PathBuf>,
    role: Option<ProcessRole>,
}

fn parse_boot_flags(args: &[String]) -> Result<BootFlags, String> {
    let mut flags = BootFlags::default();
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--check-profile" => {
                flags.check_profile = true;
                i += 1;
            }
            "--list-modules" => {
                flags.list_modules = true;
                i += 1;
            }
            "--profile" => {
                let path = args
                    .get(i + 1)
                    .ok_or_else(|| "--profile requires a path".to_string())?;
                flags.profile = Some(PathBuf::from(path));
                i += 2;
            }
            "--bundles-dir" => {
                let path = args
                    .get(i + 1)
                    .ok_or_else(|| "--bundles-dir requires a path".to_string())?;
                flags.bundles_dir = Some(PathBuf::from(path));
                i += 2;
            }
            "--role" => {
                let raw = args
                    .get(i + 1)
                    .ok_or_else(|| "--role requires api|worker|scheduler|all".to_string())?;
                flags.role = Some(ProcessRole::from_str(raw).map_err(|e| e.to_string())?);
                i += 2;
            }
            other if other.starts_with('-') => {
                return Err(format!("unknown flag: {other}"));
            }
            _ => {
                i += 1;
            }
        }
    }
    Ok(flags)
}

fn print_compiled_modules() {
    // Touch catalog so optional Module crates are linked before inventory iter.
    let _ = forge_admin_server::catalog::describe("forge.module.system");
    for id in forge_kernel::module::compiled_ids() {
        println!("{id}");
    }
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = env::args().collect();
    let flags = parse_boot_flags(&args).unwrap_or_else(|e| {
        eprintln!("cli error: {e}");
        process::exit(2);
    });

    if flags.list_modules {
        print_compiled_modules();
        process::exit(0);
    }

    if flags.check_profile {
        match profile::check_profile_text(flags.profile, flags.bundles_dir) {
            Ok(text) => {
                print!("{text}");
                process::exit(0);
            }
            Err(e) => {
                eprintln!("check-profile failed: {e}");
                process::exit(1);
            }
        }
    }

    let resolved = profile::load_boot_profile(flags.profile.clone(), flags.bundles_dir.clone())
        .unwrap_or_else(|e| {
            eprintln!("profile error: {e}");
            process::exit(1);
        });

    let role = flags.role.unwrap_or(match resolved.kind {
        HostKind::Admin => ProcessRole::All,
        HostKind::Minimal => ProcessRole::Api,
    });

    let mut cfg = match resolved.kind {
        HostKind::Admin => config::AppConfig::from_env(),
        HostKind::Minimal => config::AppConfig::from_env_minimal(role),
    }
    .unwrap_or_else(|e| {
        eprintln!("config error: {e}");
        process::exit(1);
    });
    cfg.profile_path = flags.profile;
    cfg.bundles_dir = flags.bundles_dir;
    if flags.role.is_some() {
        cfg.process_role = role;
    } else if matches!(resolved.kind, HostKind::Minimal) {
        cfg.process_role = role;
    }

    if let Err(e) = app::run(cfg).await {
        eprintln!("{e}");
        process::exit(1);
    }
}
