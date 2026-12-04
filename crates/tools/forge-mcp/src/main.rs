//! `forge-mcp` — read-only MCP stdio server (AdminResourceSpec meta tools).

use clap::Parser;
use forge_mcp::{encode_message, handle_rpc, try_decode_message, FixtureServer};
use std::io::{Read, Write};
use std::process::ExitCode;
use tokio::io::{AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::runtime::Runtime;

#[derive(Debug, Parser)]
#[command(name = "forge-mcp", about = "Read-only Forge Admin MCP stdio server (0.2)")]
struct Args {
    /// Actor user id used for AdminPolicy checks and audit rows.
    #[arg(long)]
    actor: String,

    /// Comma-separated permission codes granted to the actor (fixture mode).
    #[arg(long, default_value = "")]
    permissions: String,

    /// Use the in-memory notes/orders fixture (tests / local smoke).
    /// Production wiring against FORGE_DATABASE_URL lands with host integration.
    #[arg(long, default_value_t = false)]
    fixture: bool,
}

fn main() -> ExitCode {
    let args = Args::parse();
    if !args.fixture && std::env::var_os("FORGE_DATABASE_URL").is_none() {
        eprintln!(
            "forge-mcp: pass --fixture for the in-memory Admin fixture, or set FORGE_DATABASE_URL (host DB path not yet wired in 0.2 smoke binary)"
        );
        return ExitCode::from(2);
    }
    let perms: Vec<&str> = args
        .permissions
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    let server = FixtureServer::notes(&args.actor, &perms);
    let rt = Runtime::new().expect("tokio runtime");
    if let Err(e) = rt.block_on(serve_stdio(server)) {
        eprintln!("forge-mcp error: {e}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

async fn serve_stdio(server: FixtureServer) -> Result<(), String> {
    let stdin = tokio::io::stdin();
    let mut reader = BufReader::new(stdin);
    let mut stdout = tokio::io::stdout();
    let mut buf = Vec::new();
    let mut tmp = [0u8; 4096];

    loop {
        let n = reader.read(&mut tmp).await.map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&tmp[..n]);
        loop {
            match try_decode_message(&buf)? {
                Some((req, consumed)) => {
                    buf.drain(..consumed);
                    if let Some(resp) = handle_rpc(&server, req).await {
                        let framed = encode_message(&resp);
                        stdout.write_all(&framed).await.map_err(|e| e.to_string())?;
                        stdout.flush().await.map_err(|e| e.to_string())?;
                    }
                }
                None => break,
            }
        }
    }
    Ok(())
}

/// Sync helper for unit tests that prefer blocking IO.
#[allow(dead_code)]
fn serve_stdio_blocking(server: FixtureServer, input: &mut dyn Read, output: &mut dyn Write) {
    let rt = Runtime::new().expect("rt");
    let mut buf = Vec::new();
    let mut tmp = [0u8; 4096];
    loop {
        let n = match input.read(&mut tmp) {
            Ok(0) => break,
            Ok(n) => n,
            Err(_) => break,
        };
        buf.extend_from_slice(&tmp[..n]);
        loop {
            match try_decode_message(&buf) {
                Ok(Some((req, consumed))) => {
                    buf.drain(..consumed);
                    if let Some(resp) = rt.block_on(handle_rpc(&server, req)) {
                        let framed = encode_message(&resp);
                        let _ = output.write_all(&framed);
                        let _ = output.flush();
                    }
                }
                Ok(None) => break,
                Err(_) => return,
            }
        }
    }
}
