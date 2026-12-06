//! Outbound URL guards for AI provider / integration probes (SSRF hygiene).

use reqwest::redirect::Policy;

/// Block SSRF-shaped URLs (private / link-local / metadata / non-http(s)).
pub fn validate_provider_base_url(base: &str) -> Result<(), String> {
    let url = base
        .parse::<http::Uri>()
        .map_err(|e| format!("invalid base_url: {e}"))?;
    let scheme = url.scheme_str().unwrap_or("");
    if scheme != "https" && scheme != "http" {
        return Err(format!("base_url scheme must be http(s), got `{scheme}`"));
    }
    let host = url.host().unwrap_or("").to_ascii_lowercase();
    if host.is_empty() {
        return Err("base_url host required".into());
    }
    if host == "localhost"
        || host == "metadata.google.internal"
        || host.ends_with(".local")
        || host.starts_with("127.")
        || host == "::1"
        || host.starts_with("10.")
        || host.starts_with("192.168.")
        || host.starts_with("169.254.")
        || host.starts_with("0.")
    {
        return Err(format!(
            "base_url host `{host}` is not allowed for provider probes"
        ));
    }
    // 172.16.0.0/12
    if let Some(rest) = host.strip_prefix("172.") {
        if let Some(second) = rest.split('.').next().and_then(|s| s.parse::<u8>().ok()) {
            if (16..=31).contains(&second) {
                return Err(format!(
                    "base_url host `{host}` is not allowed for provider probes"
                ));
            }
        }
    }
    Ok(())
}

/// HTTP client for provider probes: no redirects, short connect timeout.
pub fn guarded_client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .redirect(Policy::none())
        .connect_timeout(std::time::Duration::from_secs(5))
        .timeout(std::time::Duration::from_secs(15))
        .build()
        .map_err(|e| format!("http client: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_loopback_and_metadata() {
        for bad in [
            "http://127.0.0.1/v1",
            "http://localhost/v1",
            "http://169.254.169.254/latest",
            "http://10.0.0.1/v1",
            "http://192.168.1.1/v1",
            "http://172.16.5.1/v1",
            "file:///etc/passwd",
        ] {
            assert!(
                validate_provider_base_url(bad).is_err(),
                "expected reject for {bad}"
            );
        }
    }

    #[test]
    fn accepts_public_https() {
        assert!(validate_provider_base_url("https://api.openai.com/v1").is_ok());
    }
}
