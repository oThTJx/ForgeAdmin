//! HttpOnly session cookie helpers (SPA-friendly auth without localStorage).
//!
//! Cookie name: `forge_session`. The host supplies the typed Secure policy.

use http::HeaderValue;

pub const SESSION_COOKIE_NAME: &str = "forge_session";

/// `Set-Cookie` for a new session (HttpOnly, SameSite=Lax, Path=/).
pub fn set_session_cookie(token: &str, max_age_secs: u64, secure: bool) -> HeaderValue {
    let mut value = format!(
        "{SESSION_COOKIE_NAME}={token}; Path=/; HttpOnly; SameSite=Lax; Max-Age={max_age_secs}"
    );
    if secure {
        value.push_str("; Secure");
    }
    HeaderValue::from_str(&value).unwrap_or_else(|_| HeaderValue::from_static("forge_session="))
}

/// Expire the session cookie.
pub fn clear_session_cookie(secure: bool) -> HeaderValue {
    let mut value = format!("{SESSION_COOKIE_NAME}=; Path=/; HttpOnly; SameSite=Lax; Max-Age=0");
    if secure {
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
    fn secure_flag_is_explicit() {
        let secure = set_session_cookie("tok", 60, true);
        assert!(secure.to_str().unwrap_or("").contains("Secure"));
        let insecure = set_session_cookie("tok", 60, false);
        assert!(!insecure.to_str().unwrap_or("").contains("Secure"));
        assert!(clear_session_cookie(true)
            .to_str()
            .unwrap_or("")
            .contains("Secure"));
    }
}
