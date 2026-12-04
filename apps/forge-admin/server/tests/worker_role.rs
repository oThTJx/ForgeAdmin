//! Worker role: no HTTP listener; requires database URL before binding.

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

fn http_reachable(addr: SocketAddr, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if TcpStream::connect_timeout(&addr, Duration::from_millis(100)).is_ok() {
            return true;
        }
        thread::sleep(Duration::from_millis(50));
    }
    false
}

#[test]
fn worker_without_database_fails_before_listen() {
    let bin = env!("CARGO_BIN_EXE_forge-admin");
    let profile = workspace_profile("apps/worker/profile.toml");
    let port = reserve_port();
    let addr: SocketAddr = format!("127.0.0.1:{port}").parse().unwrap();

    let output = Command::new(bin)
        .args(["--profile", &profile, "--role", "worker"])
        .env("FORGE_HTTP_HOST", "127.0.0.1")
        .env("FORGE_HTTP_PORT", port.to_string())
        .env_remove("FORGE_DATABASE_URL")
        .env_remove("FORGE_ADMIN_PASSWORD")
        .env_remove("FORGE_PROFILE_DIR")
        .output()
        .expect("spawn worker");

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !output.status.success(),
        "worker without DB must fail; stdout={}",
        String::from_utf8_lossy(&output.stdout)
    );
    assert!(
        stderr.contains("FORGE_DATABASE_URL"),
        "expected missing-database error, got:\n{stderr}"
    );
    assert!(
        !http_reachable(addr, Duration::from_millis(200)),
        "worker must not bind HTTP"
    );
}

#[test]
fn worker_with_database_binds_no_http_listener() {
    let Ok(database_url) = std::env::var("FORGE_DATABASE_URL") else {
        eprintln!("skipping live worker role: FORGE_DATABASE_URL not set");
        return;
    };
    if database_url.trim().is_empty() {
        eprintln!("skipping live worker role: FORGE_DATABASE_URL empty");
        return;
    }

    let bin = env!("CARGO_BIN_EXE_forge-admin");
    let profile = workspace_profile("apps/worker/profile.toml");
    let port = reserve_port();
    let addr: SocketAddr = format!("127.0.0.1:{port}").parse().unwrap();

    let mut child = Command::new(bin)
        .args(["--profile", &profile, "--role", "worker"])
        .env("FORGE_HTTP_HOST", "127.0.0.1")
        .env("FORGE_HTTP_PORT", port.to_string())
        .env("FORGE_DATABASE_URL", &database_url)
        .env_remove("FORGE_ADMIN_PASSWORD")
        .env_remove("FORGE_PROFILE_DIR")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn worker");

    // Give the process time to boot; it must stay up without accepting TCP.
    thread::sleep(Duration::from_secs(2));
    let reachable = http_reachable(addr, Duration::from_millis(300));

    // Confirm process still running (did not crash after start).
    let still_running = child.try_wait().ok().flatten().is_none();
    let _ = child.kill();
    let output = child.wait_with_output().expect("wait worker");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert!(
        still_running,
        "worker should stay resident; stdout={stdout}\nstderr={stderr}"
    );
    assert!(
        !reachable,
        "worker must not accept HTTP on {addr}; stdout={stdout}\nstderr={stderr}"
    );
    assert!(
        stdout.contains("forge.module.worker") || stderr.contains("forge.module.worker") || stdout.contains("HTTP disabled"),
        "expected worker module / HTTP-disabled signal; stdout={stdout}\nstderr={stderr}"
    );
}

#[test]
fn check_profile_worker_lists_only_worker_module() {
    let bin = env!("CARGO_BIN_EXE_forge-admin");
    let profile = workspace_profile("apps/worker/profile.toml");
    let output = Command::new(bin)
        .args(["--profile", &profile, "--role", "worker", "--check-profile"])
        .env_remove("FORGE_PROFILE_DIR")
        .output()
        .expect("check-profile worker");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "stderr={}", String::from_utf8_lossy(&output.stderr));
    assert!(stdout.contains("forge.module.worker"), "{stdout}");
    assert!(!stdout.contains("forge.module.system"), "worker profile must not enable system:\n{stdout}");
}
