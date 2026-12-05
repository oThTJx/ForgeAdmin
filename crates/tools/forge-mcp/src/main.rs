//! `forge-mcp` — read-only MCP stdio server (AdminResourceSpec meta tools).

use clap::Parser;
use forge_mcp::{encode_message, handle_rpc, try_decode_message, FixtureServer, HttpMcpProxy};
use std::io::{Read, Write};
use std::process::ExitCode;
use tokio::io::{AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::runtime::Runtime;

#[derive(Debug, Parser)]
#[command(
    name = "forge-mcp",
    about = "Read-only Forge Admin MCP stdio server (0.2)"
)]
struct Args {
    /// Actor user id used for AdminPolicy checks and audit rows.
    #[arg(long)]
    actor: Option<String>,

    /// Comma-separated permission codes granted to the actor (fixture mode).
    #[arg(long, default_value = "")]
    permissions: String,

    /// Use the in-memory notes/orders fixture (tests / local smoke).
    /// Production wiring against FORGE_DATABASE_URL lands with host integration.
    #[arg(long, default_value_t = false)]
    fixture: bool,

    /// Product host MCP endpoint, e.g. `http://127.0.0.1:3020/mcp`.
    #[arg(long)]
    host_url: Option<String>,

    /// Existing authenticated admin session token for the host mode.
    #[arg(long)]
    session_token: Option<String>,
}

fn main() -> ExitCode {
    let args = Args::parse();
    let rt = Runtime::new().expect("tokio runtime");
    let result = if args.fixture {
        let Some(actor) = args.actor.as_deref() else {
            eprintln!("forge-mcp: --actor is required with --fixture");
            return ExitCode::from(2);
        };
        let perms: Vec<&str> = args
            .permissions
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();
        let server = FixtureServer::notes(actor, &perms);
        rt.block_on(serve_stdio(server))
    } else {
        let Some(host_url) = args.host_url else {
            eprintln!("forge-mcp: pass --fixture or --host-url");
            return ExitCode::from(2);
        };
        let token = args
            .session_token
            .or_else(|| std::env::var("FORGE_SESSION_TOKEN").ok())
            .unwrap_or_default();
        let proxy = match HttpMcpProxy::new(host_url, token) {
            Ok(proxy) => proxy,
            Err(error) => {
                eprintln!("forge-mcp: {error}");
                return ExitCode::from(2);
            }
        };
        rt.block_on(serve_stdio_proxy(proxy))
    };
    if let Err(e) = result {
        eprintln!("forge-mcp error: {e}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

async fn serve_stdio_proxy(proxy: HttpMcpProxy) -> Result<(), String> {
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
        while let Some((request, consumed)) = try_decode_message(&buf)? {
            buf.drain(..consumed);
            let id = request.get("id").cloned();
            let response = match proxy.request(request).await {
                Ok(response) => Some(response),
                Err(error) => id.map(|id| {
                    serde_json::json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "error": { "code": -32000, "message": error }
                    })
                }),
            };
            if let Some(response) = response {
                let framed = encode_message(&response);
                stdout.write_all(&framed).await.map_err(|e| e.to_string())?;
                stdout.flush().await.map_err(|e| e.to_string())?;
            }
        }
    }
    Ok(())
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
        while let Some((req, consumed)) = try_decode_message(&buf)? {
            buf.drain(..consumed);
            if let Some(resp) = handle_rpc(&server, req).await {
                let framed = encode_message(&resp);
                stdout.write_all(&framed).await.map_err(|e| e.to_string())?;
                stdout.flush().await.map_err(|e| e.to_string())?;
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
