//! HTTP listen address resolution (ADR-024).

use std::net::{AddrParseError, SocketAddr};

/// Host + port for binding an HTTP server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HttpListenConfig {
    pub host: String,
    pub port: u16,
}

impl Default for HttpListenConfig {
    fn default() -> Self {
        Self {
            host: "127.0.0.1".into(),
            port: 3000,
        }
    }
}

impl HttpListenConfig {
    pub fn new(host: impl Into<String>, port: u16) -> Self {
        Self {
            host: host.into(),
            port,
        }
    }

    /// Resolve from process env with the default `127.0.0.1:3000`.
    ///
    /// Precedence:
    /// 1. `FORGE_HTTP_ADDR` — full `host:port` (IPv6 as `[::1]:3000`)
    /// 2. `FORGE_HTTP_HOST` / `FORGE_HTTP_PORT` overlay on the fallback
    /// 3. the caller-provided fallback
    pub fn from_env() -> Result<Self, String> {
        Self::from_env_or("127.0.0.1", 3000)
    }

    /// Like [`Self::from_env`] but with an explicit fallback when no env is set.
    pub fn from_env_or(host: impl Into<String>, port: u16) -> Result<Self, String> {
        if let Ok(addr) = std::env::var("FORGE_HTTP_ADDR") {
            let trimmed = addr.trim();
            if trimmed.is_empty() {
                return Err("FORGE_HTTP_ADDR is empty".into());
            }
            return Self::parse_addr(trimmed);
        }

        let mut cfg = Self::new(host, port);
        if let Ok(host) = std::env::var("FORGE_HTTP_HOST") {
            let host = host.trim();
            if host.is_empty() {
                return Err("FORGE_HTTP_HOST is empty".into());
            }
            cfg.host = host.to_string();
        }
        if let Ok(port) = std::env::var("FORGE_HTTP_PORT") {
            cfg.port = port
                .trim()
                .parse()
                .map_err(|_| format!("invalid FORGE_HTTP_PORT: {port}"))?;
        }
        Ok(cfg)
    }

    pub fn socket_addr(&self) -> Result<SocketAddr, AddrParseError> {
        format!("{}:{}", self.host, self.port).parse()
    }

    fn parse_addr(raw: &str) -> Result<Self, String> {
        let socket: SocketAddr = raw
            .parse()
            .map_err(|e| format!("invalid FORGE_HTTP_ADDR '{raw}': {e}"))?;
        Ok(Self {
            host: match socket {
                SocketAddr::V4(v4) => v4.ip().to_string(),
                SocketAddr::V6(v6) => format!("[{}]", v6.ip()),
            },
            port: socket.port(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ipv4_addr() {
        let cfg = HttpListenConfig::parse_addr("0.0.0.0:8080").unwrap();
        assert_eq!(cfg.host, "0.0.0.0");
        assert_eq!(cfg.port, 8080);
        assert_eq!(cfg.socket_addr().unwrap().to_string(), "0.0.0.0:8080");
    }

    #[test]
    fn default_socket() {
        let cfg = HttpListenConfig::default();
        assert_eq!(cfg.socket_addr().unwrap().to_string(), "127.0.0.1:3000");
    }

    #[test]
    fn from_env_or_uses_fallback_when_no_env() {
        for key in ["FORGE_HTTP_ADDR", "FORGE_HTTP_HOST", "FORGE_HTTP_PORT"] {
            std::env::remove_var(key);
        }
        let cfg = HttpListenConfig::from_env_or("127.0.0.1", 3010).unwrap();
        assert_eq!(cfg.port, 3010);
        assert_eq!(cfg.host, "127.0.0.1");
    }
}
