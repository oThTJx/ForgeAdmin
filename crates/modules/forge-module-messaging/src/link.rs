//! In-app notification links must be relative paths (no open redirects).

pub fn validate_in_app_link(link: &str) -> Result<(), String> {
    let trimmed = link.trim();
    if trimmed.is_empty() {
        return Err("link must not be empty".into());
    }
    if !trimmed.starts_with('/') || trimmed.starts_with("//") {
        return Err("link must be a relative in-app path".into());
    }
    if trimmed.contains("://") || trimmed.to_ascii_lowercase().starts_with("javascript:") {
        return Err("link must be a relative in-app path".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_relative_paths() {
        assert!(validate_in_app_link("/profile").is_ok());
        assert!(validate_in_app_link("/biz/orders?id=1").is_ok());
    }

    #[test]
    fn rejects_absolute_and_schemes() {
        assert!(validate_in_app_link("https://evil.example").is_err());
        assert!(validate_in_app_link("//evil.example").is_err());
        assert!(validate_in_app_link("javascript:alert(1)").is_err());
    }
}
