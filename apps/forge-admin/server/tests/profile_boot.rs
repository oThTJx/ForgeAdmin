//! Binary can resolve the embedded profile without the repository tree.

use std::process::Command;

#[test]
fn check_profile_succeeds_from_temp_cwd() {
    let bin = env!("CARGO_BIN_EXE_forge-admin");
    let tmp = std::env::temp_dir();
    let output = Command::new(bin)
        .arg("--check-profile")
        .current_dir(&tmp)
        .env_remove("FORGE_PROFILE_DIR")
        .env_remove("FORGE_BUNDLES_DIR")
        .output()
        .expect("spawn forge-admin");

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "exit={:?}\nstdout={stdout}\nstderr={stderr}",
        output.status.code()
    );
    assert!(
        stdout.contains("profile: admin"),
        "expected admin profile dump, got:\n{stdout}"
    );
    assert!(
        stdout.contains("forge.module.system"),
        "expected system module in dump, got:\n{stdout}"
    );
}

#[test]
fn check_profile_loads_explicit_file_with_embedded_bundles() {
    let bin = env!("CARGO_BIN_EXE_forge-admin");
    let manifest_dir = env!("CARGO_MANIFEST_DIR");
    let profile = format!("{manifest_dir}/../profile.toml");
    let output = Command::new(bin)
        .args(["--profile", &profile, "--check-profile"])
        .env_remove("FORGE_PROFILE_DIR")
        .output()
        .expect("spawn forge-admin");

    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(stdout.contains("profile: admin"), "{stdout}");
}
