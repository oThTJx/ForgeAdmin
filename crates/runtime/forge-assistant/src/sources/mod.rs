//! Pluggable ToolSource implementations.

pub mod mcp;
#[cfg(feature = "kb")]
pub mod docs;

pub use mcp::McpToolSource;
#[cfg(feature = "kb")]
pub use docs::{
    content_version, DocAudience, DocHit, DocsToolSource, IndexedDoc, MemoryKb,
};
