//! Aliyun and Tencent SMS verification delivery adapters.

mod aliyun;
mod clock;
mod http_body;
mod tencent;

pub use aliyun::{classify_aliyun, AliyunSmsClient, AliyunSmsConfig};
pub use tencent::{classify_tencent, TencentSmsClient, TencentSmsConfig};

/// Mask a phone for logs (`+86139****0000`); never log the full destination.
pub(crate) fn mask_phone(raw: &str) -> String {
    let chars: Vec<char> = raw
        .chars()
        .filter(|c| c.is_ascii_digit() || *c == '+')
        .collect();
    if chars.len() <= 4 {
        return "****".into();
    }
    let start_keep = (chars.len() - 4).clamp(2, 6);
    let head: String = chars.iter().take(start_keep).collect();
    let tail: String = chars[chars.len() - 4..].iter().collect();
    format!("{head}****{tail}")
}
