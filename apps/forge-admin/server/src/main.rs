//! Forge Admin host binary — config/env failure reporting and process exit.

use forge_admin_server::{app, catalog, config, database, profile};
use forge_compose::HostKind;
use forge_data_postgres::PgDatabase;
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
            other => {
                return Err(format!("unexpected argument: {other}"));
            }
        }
    }
    Ok(flags)
}

fn print_compiled_modules() {
    for id in forge_admin_server::module_registry::ids() {
        println!("{id}");
    }
}

async fn run_migrate(action: &str) -> i32 {
    let resolved = match profile::load_boot_profile(None, None) {
        Ok(resolved) => resolved,
        Err(error) => {
            eprintln!("profile error: {error}");
            return 2;
        }
    };
    let role = match resolved.kind {
        HostKind::Admin => ProcessRole::All,
        HostKind::Minimal => ProcessRole::Api,
    };
    let cfg = match resolved.kind {
        HostKind::Admin => config::AppConfig::from_env_for_role(role),
        HostKind::Minimal => config::AppConfig::from_env_minimal(role),
    };
    let cfg = match cfg {
        Ok(cfg) => cfg,
        Err(error) => {
            eprintln!("config error: {error}");
            return 2;
        }
    };
    let Some(database_url) = cfg
        .database_url
        .as_deref()
        .filter(|value| !value.trim().is_empty())
    else {
        eprintln!("FORGE_DATABASE_URL is required for migrate");
        return 2;
    };
    let db = match PgDatabase::connect(database_url).await {
        Ok(db) => db,
        Err(error) => {
            eprintln!("connect Postgres failed: {error}");
            return 2;
        }
    };
    let fragments = database::enabled_module_fragments(&resolved);
    match action {
        "status" => match database::status(&db, fragments).await {
            Ok(rows) => {
                println!(
                    "{:<40} {:>8} {:>18} {:>12}",
                    "owner", "applied", "pending", "drift"
                );
                for row in rows {
                    let pending = row
                        .pending
                        .iter()
                        .map(i64::to_string)
                        .collect::<Vec<_>>()
                        .join(",");
                    let drift = row
                        .drift
                        .iter()
                        .map(i64::to_string)
                        .collect::<Vec<_>>()
                        .join(",");
                    println!(
                        "{:<40} {:>8} {:>18} {:>12}",
                        row.owner_id,
                        row.applied,
                        if pending.is_empty() {
                            "-".into()
                        } else {
                            pending
                        },
                        if drift.is_empty() { "-".into() } else { drift }
                    );
                }
                0
            }
            Err(error) => {
                eprintln!("migrate status failed: {error}");
                1
            }
        },
        "verify" => match async {
            database::verify(&db, fragments).await?;
            database::rls::verify(&db).await
        }
        .await
        {
            Ok(()) => {
                println!("migrations verified: no pending changes or drift");
                0
            }
            Err(error) => {
                eprintln!("migration verification failed: {error}");
                1
            }
        },
        "up" => {
            let owners: Vec<String> = catalog::enabled_module_ids(&resolved).into_iter().collect();
            let guard = match forge_data_postgres::acquire_global_migrate_lock(&db).await {
                Ok(guard) => guard,
                Err(error) => {
                    eprintln!("acquire migrate lock failed: {error}");
                    return 1;
                }
            };
            let result = async {
                database::assert_removal_guard(&db, &owners).await?;
                database::apply(&db, fragments).await?;
                database::rls::verify(&db).await
            }
            .await;
            let _ = guard.release().await;
            match result {
                Ok(()) => {
                    println!("migrations applied");
                    0
                }
                Err(error) => {
                    eprintln!("migrate up failed: {error}");
                    1
                }
            }
        }
        other => {
            eprintln!("usage: forge-admin migrate <status|up|verify> (got `{other}`)");
            2
        }
    }
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = env::args().collect();
    if args.get(1).map(String::as_str) == Some("migrate") {
        let action = args.get(2).map(String::as_str).unwrap_or("status");
        let code = run_migrate(action).await;
        process::exit(code);
    }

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

    let default_role = match resolved.kind {
        HostKind::Admin => ProcessRole::All,
        HostKind::Minimal => ProcessRole::Api,
    };
    let role = match flags.role {
        Some(role) => role,
        None => config::resolve_process_role(
            env::var("FORGE_PROCESS_ROLE").ok().as_deref(),
            default_role,
        )
        .unwrap_or_else(|e| {
            eprintln!("config error: {e}");
            process::exit(1);
        }),
    };

    let cfg = match resolved.kind {
        HostKind::Admin => config::AppConfig::from_env_for_role(role),
        HostKind::Minimal => config::AppConfig::from_env_minimal(role),
    }
    .unwrap_or_else(|e| {
        eprintln!("config error: {e}");
        process::exit(1);
    });

    if let Err(e) = app::run(cfg, resolved).await {
        eprintln!("{e}");
        process::exit(1);
    }
}

#[cfg(test)]
mod boot_flag_tests {
    use super::parse_boot_flags;
    use forge_kernel::runtime::ProcessRole;

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_string()).collect()
    }

    #[test]
    fn boot_flags_parse_known_options() {
        let flags = parse_boot_flags(&args(&[
            "forge-admin",
            "--profile",
            "profile.toml",
            "--role",
            "worker",
            "--check-profile",
        ]))
        .expect("valid flags");
        assert_eq!(
            flags.profile.as_deref(),
            Some(std::path::Path::new("profile.toml"))
        );
        assert_eq!(flags.role, Some(ProcessRole::Worker));
        assert!(flags.check_profile);
    }

    #[test]
    fn boot_flags_reject_positionals() {
        let error = parse_boot_flags(&args(&["forge-admin", "profile.toml"]))
            .expect_err("positional arguments are ambiguous");
        assert!(error.contains("unexpected argument"));
    }
}
