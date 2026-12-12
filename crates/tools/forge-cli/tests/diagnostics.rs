//! Authoring diagnostic envelopes (Plan 3B Task 5).

use forge_cli::commands::check::CheckReport;
use forge_cli::commands::doctor::{classify_failure, codes, DoctorReport};

#[test]
fn authoring_codes_are_stable_and_actionable() {
    let cases = [
        (
            "required capability demo.refund missing from catalog",
            "bundles/refunds.bundle.toml",
            codes::CAPABILITY_MISSING,
            "compose",
        ),
        (
            "duplicate capability id orders.create ownership conflict",
            "crates/modules/forge-module-orders",
            codes::OWNERSHIP_CONFLICT,
            "module",
        ),
        (
            "bad descriptor: unknown field foo on CapabilityDescriptor",
            "crates/modules/forge-module-demo/src/lib.rs",
            codes::BAD_DESCRIPTOR,
            "module",
        ),
        (
            "seam preflight unsatisfied: requires jobs.worker missing",
            "apps/worker/profile.toml",
            codes::SEAM_MISSING,
            "compose",
        ),
        (
            "profile enables forge.module.orders but cargo feature omission",
            "apps/forge-admin/profile.toml",
            codes::FEATURE_MISSING,
            "profile",
        ),
        (
            "projection mismatch: Admin resource_id conflict with existing contribution",
            "crates/runtime/forge-admin-runtime",
            codes::PROJECTION_MISMATCH,
            "projection",
        ),
    ];

    for (raw, path, code, owner) in cases {
        let report = classify_failure(raw, path);
        assert_eq!(report.code, code, "raw={raw}");
        assert_eq!(report.owner, owner, "raw={raw}");
        assert_eq!(report.path, path);
        assert!(!report.hint.is_empty());
        assert_ne!(report.code, report.hint);
        assert_eq!(
            report,
            DoctorReport::new(code, owner, path, report.hint.clone())
        );
    }
}

#[test]
fn check_report_maps_errors_to_doctor_codes() {
    let report = CheckReport {
        ok: false,
        errors: vec![
            "seam preflight unsatisfied: requires health.ready".into(),
            "duplicate resource_id orders ownership".into(),
        ],
    };
    let docs = report.doctor_reports("forge check");
    assert_eq!(docs.len(), 2);
    assert_eq!(docs[0].code, codes::SEAM_MISSING);
    assert_eq!(docs[1].code, codes::OWNERSHIP_CONFLICT);
}
