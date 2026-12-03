//! HttpOnly session cookie helpers (SPA-friendly auth without localStorage).
//!
//! Cookie name: `forge_session`. Set `FORGE_COOKIE_SECURE=1` behind HTTPS.

use http::HeaderValue;

pub const SESSION_COOKIE_NAME: &str = "forge_session";

fn secure_flag() -> bool {
    match std::env::var("FORGE_COOKIE_SECURE")
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase()
        .as_str()
    {
        "1" | "true" | "on" | "yes" => true,
        "0" | "false" | "off" | "no" => false,
        // Auto: Secure when public URL is HTTPS (production reverse-proxy posture).
        _ => std::env::var("FORGE_PUBLIC_URL")
            .ok()
            .map(|u| u.trim().to_ascii_lowercase())
            .is_some_and(|u| u.starts_with("https://")),
    }
}

/// `Set-Cookie` for a new session (HttpOnly, SameSite=Lax, Path=/).
pub fn set_session_cookie(token: &str, max_age_secs: u64) -> HeaderValue {
    let mut value = format!(
        "{SESSION_COOKIE_NAME}={token}; Path=/; HttpOnly; SameSite=Lax; Max-Age={max_age_secs}"
    );
    if secure_flag() {
        value.push_str("; Secure");
    }
    HeaderValue::from_str(&value).unwrap_or_else(|_| HeaderValue::from_static("forge_session="))
}

/// Expire the session cookie.
pub fn clear_session_cookie() -> HeaderValue {
    let mut value = format!("{SESSION_COOKIE_NAME}=; Path=/; HttpOnly; SameSite=Lax; Max-Age=0");
    if secure_flag() {
        value.push_str("; Secure");
    }
    HeaderValue::from_str(&value).unwrap_or_else(|_| HeaderValue::from_static("forge_session="))
}

/// Extract `forge_session` from a Cookie header value.
pub fn session_token_from_cookie_header(cookie_header: &str) -> Option<String> {
    for part in cookie_header.split(';') {
        let part = part.trim();
        if let Some(rest) = part.strip_prefix(SESSION_COOKIE_NAME) {
            let rest = rest.trim_start();
            if let Some(value) = rest.strip_prefix('=') {
                let value = value.trim();
                if !value.is_empty() {
                    return Some(value.to_string());
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_named_cookie() {
        let h = "a=1; forge_session=abc-def; b=2";
        assert_eq!(
            session_token_from_cookie_header(h).as_deref(),
            Some("abc-def")
        );
    }

    #[test]
    fn missing_cookie_is_none() {
        assert!(session_token_from_cookie_header("a=1; b=2").is_none());
    }

    #[test]
    fn secure_auto_from_public_https_url() {
        // Isolate from ambient env for this process-local assertion.
        std::env::remove_var("FORGE_COOKIE_SECURE");
        std::env::set_var("FORGE_PUBLIC_URL", "https://admin.example.com");
        let v = set_session_cookie("tok", 60);
        assert!(
            v.to_str().unwrap_or("").contains("Secure"),
            "https public URL should set Secure"
        );
        std::env::set_var("FORGE_COOKIE_SECURE", "0");
        let v = set_session_cookie("tok", 60);
        assert!(
            !v.to_str().unwrap_or("").contains("Secure"),
            "explicit off must win"
        );
        std::env::remove_var("FORGE_COOKIE_SECURE");
        std::env::remove_var("FORGE_PUBLIC_URL");
    }
}
