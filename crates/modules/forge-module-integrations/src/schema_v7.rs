use forge_admin_runtime::MigrationFragment;

/// Ledger fragment 10 — drop unused `forge_sms_templates` (templates live in messaging).
pub const DROP_SMS_TEMPLATES_SQL: &str = r#"
DROP TABLE IF EXISTS forge_sms_templates;
"#;

pub fn sms_templates_drop_fragments() -> Vec<MigrationFragment> {
    vec![MigrationFragment::new(
        10,
        "integration-drop-sms-templates",
        DROP_SMS_TEMPLATES_SQL,
    )]
}
