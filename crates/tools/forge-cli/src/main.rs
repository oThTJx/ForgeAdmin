//! Forge CLI — platform check/doctor/schema/migrate tooling + optional app scaffold.

use clap::{Parser, Subcommand};
use forge_cli::commands::{check, doctor, inspect, migrate, schema};
use forge_cli::error::{CliError, CliResult};
use forge_cli::{new_app, SUCCESS};
use std::path::PathBuf;
use std::process::ExitCode;

#[derive(Debug, Parser)]
#[command(
    name = "forge",
    about = "Forge platform CLI",
    disable_help_subcommand = true
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// Validate routes / host contracts (same OpenAPI checked builder as startup).
    Check,
    /// Print actionable environment diagnostics.
    Doctor,
    /// Dump the Capability catalog inspect document (same objects as preflight).
    Inspect {
        /// Emit versioned JSON (required for machine consumers).
        #[arg(long)]
        json: bool,
    },
    /// Start configured process roles from a manifest (inspection milestone).
    Dev {
        #[arg(long)]
        manifest: Option<PathBuf>,
    },
    /// Admin schema tooling.
    Schema {
        #[command(subcommand)]
        command: SchemaCmd,
    },
    /// Migration plan / checksum check.
    Migrate {
        #[command(subcommand)]
        command: MigrateCmd,
    },
    /// Scaffold a thin AdminRuntime host (`forge new app`).
    New {
        #[arg(value_name = "KIND")]
        kind: String,
        #[arg(value_name = "NAME")]
        name: Option<String>,
        #[arg(long, short = 'o')]
        out: Option<PathBuf>,
    },
}

#[derive(Debug, Subcommand)]
enum SchemaCmd {
    /// Write deterministic Admin schema JSON.
    Export { path: PathBuf },
}

#[derive(Debug, Subcommand)]
enum MigrateCmd {
    /// List pending vs applied migrations for the sample plan.
    Plan,
    /// Reject changed applied migration checksums.
    Check,
}

fn main() -> ExitCode {
    let cli = match Cli::try_parse() {
        Ok(c) => c,
        Err(e) => {
            // Clap already prints usage for --help / parse errors.
            e.print().ok();
            let code = if e.use_stderr() {
                forge_cli::USAGE
            } else {
                SUCCESS
            };
            return ExitCode::from(code);
        }
    };

    let result = match run(cli) {
        Ok(()) => return ExitCode::from(SUCCESS),
        Err(e) => e,
    };
    result.into_exit()
}

fn run(cli: Cli) -> CliResult<()> {
    match cli.command {
        Commands::Check => {
            let rt =
                tokio::runtime::Runtime::new().map_err(|e| CliError::Operational(e.to_string()))?;
            rt.block_on(check::run_default())
        }
        Commands::Doctor => doctor::run(),
        Commands::Inspect { json } => {
            if !json {
                return Err(CliError::Usage(
                    "forge inspect requires --json (versioned catalog projection)".into(),
                ));
            }
            // Baseline: empty observations over known platform module ids.
            // Hosts with CapabilityContribution feed the same CapabilityCatalog type.
            let out = inspect::empty_catalog_json(&[
                "forge.module.system",
                "forge.module.task",
                "forge.module.storage",
                "forge.module.orders",
                "forge.module.crm",
            ])?;
            println!("{out}");
            Ok(())
        }
        Commands::Dev { manifest } => forge_cli::commands::dev::run(manifest),
        Commands::Schema {
            command: SchemaCmd::Export { path },
        } => schema::run(path.to_string_lossy().as_ref()),
        Commands::Migrate {
            command: MigrateCmd::Plan,
        } => {
            let rt =
                tokio::runtime::Runtime::new().map_err(|e| CliError::Operational(e.to_string()))?;
            rt.block_on(migrate::run_plan())
        }
        Commands::Migrate {
            command: MigrateCmd::Check,
        } => {
            let rt =
                tokio::runtime::Runtime::new().map_err(|e| CliError::Operational(e.to_string()))?;
            rt.block_on(migrate::run_check())
        }
        Commands::New { kind, name, out } => {
            let mut args = vec![kind];
            if let Some(n) = name {
                args.push(n);
            }
            if let Some(o) = out {
                args.push("--out".into());
                args.push(o.to_string_lossy().into_owned());
            }
            new_app::run(&args).map_err(CliError::Operational)
        }
    }
}
