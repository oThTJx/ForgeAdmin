//! Aliyun and Tencent SMS verification delivery adapters.

mod aliyun;
mod clock;
mod http_body;
mod tencent;

pub use aliyun::{AliyunSmsClient, AliyunSmsConfig};
pub use tencent::{TencentSmsClient, TencentSmsConfig};
