//! Doctor classification contract (Plan 4C).

use forge_cli::commands::doctor::{classify_failure, codes, DoctorReport};

#[test]
fn frozen_codes_cover_contract_feature_startup_runtime() {
    let cases = [
        (
            "unsupported major 2 for capability descriptor",
            "crates/contracts",
            codes::CONTRACT_VERSION,
            "contracts",
        ),
        (
            "profile enables forge.module.orders but Cargo feature missing",
            "apps/forge-admin/profile.toml",
            codes::FEATURE_MISSING,
            "profile",
        ),
        (
            "missing binding SharedExecutor in container",
            "apps/forge-admin/server",
            codes::STARTUP_DI,
            "host",
        ),
        (
            "postgres connection refused",
            "runtime",
            codes::RUNTIME_DOWN,
            "runtime",
        ),
    ];

    for (raw, path, code, owner) in cases {
        let report = classify_failure(raw, path);
        assert_eq!(
            report,
            DoctorReport::new(code, owner, path, report.hint.clone()),
            "raw={raw}"
        );
        assert_eq!(report.code, code);
        assert_eq!(report.owner, owner);
        assert_eq!(report.path, path);
        assert!(!report.hint.is_empty());
    }
}

#[test]
fn human_text_is_not_the_machine_code() {
    let report = classify_failure("format_version incompatible major", "inspect.json");
    assert_eq!(report.code, codes::CONTRACT_VERSION);
    assert_ne!(report.code, report.hint);
    assert_ne!(report.code, report.path);
}
