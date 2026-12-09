//! Pluggable ToolSource implementations.

pub mod capabilities;
#[cfg(feature = "kb")]
pub mod docs;
pub mod mcp;

pub use capabilities::{CapabilityToolSource, AUDIENCE_ATTR, PERMISSIONS_ATTR};
#[cfg(feature = "kb")]
pub use docs::{
    content_version, docs_search_parameters, parse_index_file, DocAudience, DocHit, DocsToolSource,
    IndexedDoc, MemoryKb,
};
#[cfg(feature = "postgres")]
pub use docs::{PgDocsToolSource, PG_KB_SCHEMA_SQL};
pub use mcp::{McpFailMode, McpToolSource};
