//! Aliyun and Tencent SMS verification delivery adapters.

mod aliyun;
mod clock;
mod tencent;

pub use aliyun::{AliyunSmsClient, AliyunSmsConfig};
pub use tencent::{TencentSmsClient, TencentSmsConfig};
