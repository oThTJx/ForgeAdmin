use forge_config::{load_from_str, load_with_env, ConfigError, Validate};
use serde::Deserialize;

#[derive(Debug, Deserialize)]
struct AppConfig {
    app: AppSection,
}

#[derive(Debug, Deserialize)]
struct AppSection {
    name: String,
    #[serde(default)]
    workers: u32,
}

impl Validate for AppConfig {
    fn validate(&self) -> forge_config::ConfigResult<()> {
        if self.app.name.trim().is_empty() {
            return Err(ConfigError::Validation(
                "app.name must not be empty".into(),
            ));
        }
        if self.app.workers > 10_000 {
            return Err(ConfigError::Validation(
                "app.workers too large".into(),
            ));
        }
        Ok(())
    }
}

#[test]
fn valid_toml_loads() {
    let cfg: AppConfig = load_from_str(
        r#"
        [app]
        name = "demo"
        workers = 4
        "#,
    )
    .unwrap();
    assert_eq!(cfg.app.name, "demo");
    assert_eq!(cfg.app.workers, 4);
}

#[test]
fn validation_blocks_bad_config() {
    let err = load_from_str::<AppConfig>(
        r#"
        [app]
        name = ""
        "#,
    )
    .unwrap_err();
    assert!(matches!(err, ConfigError::Validation(_)));
}

#[test]
fn env_overlay_overrides_name() {
    std::env::set_var("FORGE_APP__NAME", "from-env");
    let cfg: AppConfig = load_with_env(
        r#"
        [app]
        name = "file"
        workers = 1
        "#,
        "FORGE_",
    )
    .unwrap();
    std::env::remove_var("FORGE_APP__NAME");
    assert_eq!(cfg.app.name, "from-env");
}
