//! Combines Admin notes listing with Agent run-state serialize/resume.

use forge_admin_runtime::{
    notes_resource, AdminPrincipal, AdminRuntime, MemoryNotesStore, PermissionPolicy, UserQuery,
};
use forge_contracts::agent::AgentRunState;
use std::sync::Arc;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let store = Arc::new(MemoryNotesStore::new());
    store.insert("n1", "demo", "hello", true);
    let mut admin = AdminRuntime::new(PermissionPolicy::new());
    admin.register(notes_resource(), store)?;

    let principal = AdminPrincipal::new("demo", ["notes.access", "notes.field.internal_score"]);
    let page = admin.list(&principal, UserQuery::new("notes")).await?;
    println!("notes={}", page.total);

    let state = AgentRunState::new("run-1", "conv-1", "summarize notes", Vec::new());
    let bytes = state.to_json()?;
    let restored = AgentRunState::from_json(&bytes)?;
    println!("agent_run={} status={:?}", restored.run_id, restored.status);
    Ok(())
}
