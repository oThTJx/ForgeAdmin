//! Forge CLI — platform check/doctor/schema/migrate/extension tooling + optional app scaffold.

use clap::{Parser, Subcommand};
use forge_cli::commands::{check, doctor, extension, extension_package, migrate, schema};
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
    /// Extension scaffold and validation.
    Extension {
        #[command(subcommand)]
        command: ExtensionCmd,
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

#[derive(Debug, Subcommand)]
enum ExtensionCmd {
    /// Generate an external extension crate.
    New { path: PathBuf },
    /// Validate manifest + preflight (+ cargo check when present).
    Test { path: PathBuf },
    /// Build a validated extension package (manifest/schema/migrations/checksum).
    Package { path: PathBuf },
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
        Commands::Extension {
            command: ExtensionCmd::New { path },
        } => extension::run_new(path.to_string_lossy().as_ref()),
        Commands::Extension {
            command: ExtensionCmd::Test { path },
        } => extension::run_test(path.to_string_lossy().as_ref()),
        Commands::Extension {
            command: ExtensionCmd::Package { path },
        } => extension_package::run(path.to_string_lossy().as_ref()),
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
