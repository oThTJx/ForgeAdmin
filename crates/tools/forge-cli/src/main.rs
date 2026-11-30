//! Forge CLI — `forge new app` scaffold (optional). Extension model is STANDARDS + AI, not codegen.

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
        "new" => new_app::run(&args),
        "help" | "-h" | "--help" => {
            print_help();
            Ok(())
        }
        "generate" | "g" => Err(
            "removed: `forge generate` codegen is not the extension model — follow docs/STANDARDS.md (plugins/ + AI)"
                .into(),
        ),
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
Forge CLI

Usage:
  forge new app <Name> [--out DIR]

Scaffold a thin AdminRuntime host. New business modules: write a plugin under
plugins/ per docs/STANDARDS.md (AI or human) — do not add a codegen wizard.

Examples:
  forge new app my-admin
"
    );
}
