//! Single-binary profile hosts: api-minimal serves /health without Admin routes.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

fn workspace_profile(rel: &str) -> String {
    // CARGO_MANIFEST_DIR = apps/forge-admin/server → workspace root is ../../..
    let manifest = env!("CARGO_MANIFEST_DIR");
    format!("{manifest}/../../../{rel}")
}

fn reserve_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind probe");
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    port
}

fn wait_http_ok(addr: SocketAddr, path: &str, timeout: Duration) -> Option<u16> {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if let Some(code) = http_get_status(addr, path) {
            return Some(code);
        }
        thread::sleep(Duration::from_millis(50));
    }
    None
}

fn http_get_status(addr: SocketAddr, path: &str) -> Option<u16> {
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_millis(200)).ok()?;
    stream
        .set_read_timeout(Some(Duration::from_millis(500)))
        .ok()?;
    let req = format!(
        "GET {path} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n\r\n",
        addr
    );
    stream.write_all(req.as_bytes()).ok()?;
    let mut buf = Vec::new();
    let _ = stream.read_to_end(&mut buf);
    let text = String::from_utf8_lossy(&buf);
    let status = text.lines().next()?.strip_prefix("HTTP/1.1 ")?;
    status.split_whitespace().next()?.parse().ok()
}

#[test]
fn api_minimal_serves_health_without_admin_or_database() {
    let bin = env!("CARGO_BIN_EXE_forge-admin");
    let profile = workspace_profile("apps/api-minimal/profile.toml");
    let port = reserve_port();
    let addr: SocketAddr = format!("127.0.0.1:{port}").parse().unwrap();

    let mut child = Command::new(bin)
        .args([
            "--profile",
            &profile,
            "--role",
            "api",
        ])
        .env("FORGE_HTTP_HOST", "127.0.0.1")
        .env("FORGE_HTTP_PORT", port.to_string())
        .env_remove("FORGE_DATABASE_URL")
        .env_remove("FORGE_ADMIN_PASSWORD")
        .env_remove("FORGE_PROFILE_DIR")
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn forge-admin api-minimal");

    let health = wait_http_ok(addr, "/health", Duration::from_secs(15));
    let admin = http_get_status(addr, "/admin/users");
    let _ = child.kill();
    let _ = child.wait();

    assert_eq!(health, Some(200), "expected /health 200");
    assert_eq!(admin, Some(404), "expected /admin/users 404, got {admin:?}");
}

#[test]
fn check_profile_api_minimal_and_worker() {
    let bin = env!("CARGO_BIN_EXE_forge-admin");
    for (rel, needle) in [
        ("apps/api-minimal/profile.toml", "forge.module.health"),
        ("apps/worker/profile.toml", "forge.module.worker"),
    ] {
        let profile = workspace_profile(rel);
        let output = Command::new(bin)
            .args(["--profile", &profile, "--check-profile"])
            .env_remove("FORGE_PROFILE_DIR")
            .output()
            .expect("check-profile");
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            output.status.success(),
            "{rel} stderr={}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(
            stdout.contains(needle),
            "{rel} dump missing {needle}:\n{stdout}"
        );
    }
}
