//! Forge CLI — `forge generate resource` / `forge new app`.

mod generate;
mod new_app;
mod workspace;

use std::env;
use std::process::ExitCode;

fn main() -> ExitCode {
    let mut args = env::args().skip(1).collect::<Vec<_>>();
    if args.is_empty() {
        print_help();
        return ExitCode::FAILURE;
    }
    let cmd = args.remove(0);
    let result = match cmd.as_str() {
        "generate" | "g" => generate::run(&args),
        "new" => new_app::run(&args),
        "help" | "-h" | "--help" => {
            print_help();
            Ok(())
        }
        other => Err(format!("unknown command: {other}")),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            print_help();
            ExitCode::FAILURE
        }
    }
}

fn print_help() {
    eprintln!(
        "\
Forge CLI (rapid-dev)

Usage:
  forge generate resource <Name> [--fields k:type,...] [--out DIR] [--wire]
  forge new app <Name> [--out DIR]

Examples:
  forge generate resource Order --fields title:text,qty:int,owner_id:text
  forge generate resource Product --out apps/my-admin --wire
  forge new app my-admin

Types: text|string, int|i64, bool, float
--wire patches src/main.rs at // forge:wire-register and // forge:wire-routes
"
    );
}
