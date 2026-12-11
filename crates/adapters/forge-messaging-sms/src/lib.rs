//! Aliyun and Tencent SMS verification delivery adapters.

mod aliyun;
mod clock;
mod http_body;
mod tencent;

pub use aliyun::{classify_aliyun, AliyunSmsClient, AliyunSmsConfig};
pub use tencent::{classify_tencent, TencentSmsClient, TencentSmsConfig};
