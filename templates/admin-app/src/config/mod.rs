//! Typed host configuration for the template (minimal).

#[derive(Debug, Clone, Default)]
pub struct Config {
    pub public_url: Option<String>,
}

/// Load config from the environment. Invalid absolute URLs are ignored here;
/// product hosts validate `FORGE_PUBLIC_URL` at startup.
pub fn load() -> Config {
    Config {
        public_url: std::env::var("FORGE_PUBLIC_URL").ok().filter(|s| !s.is_empty()),
    }
}
