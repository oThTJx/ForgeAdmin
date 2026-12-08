//! Agent CLI sample (ADR-001 / ADR-009): Runner without Web or Admin.

use forge_agent::{
    AgentPrincipal, AgentRunner, MemoryCheckpointer, MemoryTrace, PlannedStep, ScriptPlanner,
    ToolContext, ToolDefinition, ToolFuture, ToolHandler, ToolRegistry, TraceEvent,
};
use forge_kernel::core::Cancellation;
use serde_json::{json, Value};
use std::sync::Arc;

struct EchoTool;

impl ToolHandler for EchoTool {
    fn invoke<'a>(&'a self, ctx: ToolContext<'a>) -> ToolFuture<'a> {
        Box::pin(async move { Ok(ctx.input) })
    }
}

struct GreeterTool;

impl ToolHandler for GreeterTool {
    fn invoke<'a>(&'a self, ctx: ToolContext<'a>) -> ToolFuture<'a> {
        Box::pin(async move {
            let name = ctx
                .input
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or("world");
            Ok(json!({ "hello": name }))
        })
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut tools = ToolRegistry::new();
    tools.register(
        ToolDefinition::new("echo", "tools.echo").idempotent(true),
        Arc::new(EchoTool),
    );
    tools.register(
        ToolDefinition::new("greet", "tools.greet"),
        Arc::new(GreeterTool),
    );

    let trace = Arc::new(MemoryTrace::new());
    let runner = AgentRunner::new(tools, Arc::new(MemoryCheckpointer::new()), trace.clone());

    let principal =
        AgentPrincipal::new("cli-user", ["tools.echo", "tools.greet"]).with_entry("agent-cli");
    let planner = ScriptPlanner::new(vec![
        PlannedStep::InvokeTool {
            name: "greet".into(),
            input: json!({ "name": "forge" }),
        },
        PlannedStep::InvokeTool {
            name: "echo".into(),
            input: json!({ "ping": true }),
        },
        PlannedStep::Done {
            output: json!({ "status": "ok" }),
        },
    ]);

    let result = runner
        .run(&principal, &Cancellation::new(), &planner)
        .await?;

    println!("run_id={}", result.run_id);
    println!("output={}", result.output);
    for step in &result.steps {
        println!("  step {} tool={} out={}", step.seq, step.tool, step.output);
    }

    let events = trace.events();
    assert!(events
        .iter()
        .any(|e| matches!(e, TraceEvent::RunStarted { .. })));
    assert!(events
        .iter()
        .any(|e| matches!(e, TraceEvent::RunFinished { .. })));
    assert_eq!(result.output, json!({ "status": "ok" }));
    assert_eq!(result.steps.len(), 2);
    assert_eq!(result.steps[0].output, json!({ "hello": "forge" }));
    assert_eq!(result.steps[1].output, json!({ "ping": true }));

    // Compile-time / Cargo proof: this binary stays agent-only (no HTTP runtime).
    let _unused: Option<Value> = None;
    Ok(())
}
