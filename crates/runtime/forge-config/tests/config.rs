use forge_config::{
    CliOverrides, ConfigBuilder, ConfigError, ConfigSnapshot, ConfigSource, EnvSource, MapSource,
    SecretProvider, SecretString, TomlSource,
};
use serde_json::json;
use std::collections::BTreeMap;
use std::sync::Mutex;

#[test]
fn source_precedence_later_wins() {
    let snap = ConfigBuilder::new()
        .defaults(json!({
            "http": { "port": 3000, "host": "127.0.0.1" },
            "app": { "name": "defaults" }
        }))
        .source(TomlSource::from_str(
            r#"
            [http]
            port = 3020
            [app]
            name = "toml"
            "#,
        ))
        .source(MapSource::env_like([
            ("FORGE_HTTP__PORT", "8080"),
            ("FORGE_APP__NAME", "env"),
        ]))
        .source(CliOverrides::from_pairs([
            ("app.name", json!("cli")),
            ("http.host", json!("0.0.0.0")),
        ]))
        .load()
        .expect("load");

    assert_eq!(snap.get("http.port"), Some(&json!(8080)));
    assert_eq!(snap.get("http.host"), Some(&json!("0.0.0.0")));
    assert_eq!(snap.get("app.name"), Some(&json!("cli")));
    assert_eq!(
        snap.source_trace(),
        &[
            "defaults",
            "toml",
            "env",
            "cli",
        ]
    );
}

#[test]
fn unknown_critical_fields_fail_validation() {
    let schema = json!({
        "type": "object",
        "additionalProperties": false,
        "properties": {
            "http": {
                "type": "object",
                "additionalProperties": false,
                "properties": {
                    "port": { "type": "integer" }
                },
                "required": ["port"]
            }
        },
        "required": ["http"]
    });
    let snap = ConfigBuilder::new()
        .defaults(json!({ "http": { "port": 3020 }, "extra": true }))
        .load()
        .unwrap();
    let err = snap
        .validate_against(&schema)
        .expect_err("unknown critical");
    assert!(matches!(err, ConfigError::UnknownCritical { .. }));
}

#[test]
fn secret_string_redacts_debug_and_serialize() {
    let secret = SecretString::new("super-secret");
    let debug = format!("{secret:?}");
    assert!(!debug.contains("super-secret"));
    assert!(debug.contains("redacted"));
    assert_eq!(secret.to_string(), "[REDACTED]");

    let encoded = serde_json::to_value(&secret).expect("serialize");
    assert_eq!(encoded, json!("[REDACTED]"));
    assert_eq!(secret.reveal(), "super-secret");
}

#[test]
fn secret_provider_injects_opaque_values() {
    #[derive(Default)]
    struct MemSecrets {
        values: Mutex<BTreeMap<String, String>>,
    }

    impl SecretProvider for MemSecrets {
        fn get(&self, key: &str) -> Result<Option<SecretString>, ConfigError> {
            Ok(self
                .values
                .lock()
                .unwrap()
                .get(key)
                .cloned()
                .map(SecretString::new))
        }
    }

    let provider = MemSecrets::default();
    provider
        .values
        .lock()
        .unwrap()
        .insert("database.password".into(), "p@ss".into());

    let snap = ConfigBuilder::new()
        .defaults(json!({
            "database": { "url": "postgres://localhost/forge", "password": null }
        }))
        .secret_path("database.password")
        .secret_provider(provider)
        .load()
        .expect("load");

    assert_eq!(
        snap.get("database.url"),
        Some(&json!("postgres://localhost/forge"))
    );
    assert_eq!(snap.secret("database.password").map(SecretString::reveal), Some("p@ss"));
    let redacted = snap.redacted_json();
    assert_eq!(redacted["database"]["password"], json!("[REDACTED]"));
    assert!(!serde_json::to_string(&redacted).unwrap().contains("p@ss"));
}

#[test]
fn plugin_config_validates_against_manifest_schema() {
    let schema = json!({
        "type": "object",
        "additionalProperties": false,
        "properties": {
            "batch_size": { "type": "integer" },
            "enabled": { "type": "boolean" }
        },
        "required": ["batch_size", "enabled"]
    });
    let snap = ConfigBuilder::new()
        .defaults(json!({
            "plugins": {
                "orders": { "batch_size": 50, "enabled": true }
            }
        }))
        .load()
        .unwrap();
    snap.validate_plugin("orders", &schema)
        .expect("plugin ok");

    let bad = ConfigBuilder::new()
        .defaults(json!({
            "plugins": {
                "orders": { "batch_size": "nope", "enabled": true, "extra": 1 }
            }
        }))
        .load()
        .unwrap();
    assert!(bad.validate_plugin("orders", &schema).is_err());
}

#[test]
fn restart_required_changes_are_explicit() {
    let before = ConfigBuilder::new()
        .defaults(json!({
            "http": { "port": 3020 },
            "database": { "url": "postgres://a" }
        }))
        .restart_required("http.port")
        .restart_required("database.url")
        .load()
        .unwrap();
    let after = ConfigBuilder::new()
        .defaults(json!({
            "http": { "port": 8080 },
            "database": { "url": "postgres://a" },
            "log": { "level": "debug" }
        }))
        .restart_required("http.port")
        .restart_required("database.url")
        .load()
        .unwrap();

    let changed = before.restart_required_diff(&after);
    assert_eq!(changed, vec!["http.port".to_string()]);
    assert!(before.requires_restart("http.port"));
    assert!(!before.requires_restart("log.level"));
}

#[test]
fn env_source_uses_forge_prefix() {
    let mut snap = ConfigSnapshot::empty();
    EnvSource::from_pairs([("FORGE_HTTP__PORT", "9090"), ("OTHER_X", "1")])
        .apply(&mut snap)
        .unwrap();
    assert_eq!(snap.get("http.port"), Some(&json!(9090)));
    assert!(snap.get("other.x").is_none());
}
