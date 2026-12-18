//! Assistant turn load bench (Plan D Task D3).
//!
//! Default path uses in-memory store + scripted model (no database).

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use criterion::{criterion_group, criterion_main, Criterion};
use forge_agent::{
    AgentMessage, MemoryModelAttemptStore, ModelFuture, ModelGateway, ModelRequest, ModelResponse,
    ModelTurnEvent, ModelTurnStream, StreamingModelGateway, TokenUsage, ToolRegistry,
};
use forge_assistant::{
    AssistantAuthority, AssistantTurnService, Audience, MemoryAssistantAgentStore, MemoryAuditSink,
    TenantScope, TurnInput,
};
use futures_util::stream::{self, StreamExt};

struct ScriptedModel;

impl ModelGateway for ScriptedModel {
    fn complete<'a>(&'a self, _request: &'a ModelRequest) -> ModelFuture<'a> {
        Box::pin(async move {
            Ok(ModelResponse {
                message: AgentMessage::assistant("bench ok"),
                tool_calls: vec![],
                usage: TokenUsage {
                    input_tokens: 1,
                    output_tokens: 1,
                },
                raw: None,
            })
        })
    }
}

impl StreamingModelGateway for ScriptedModel {
    fn stream_complete<'a>(&'a self, request: &'a ModelRequest) -> ModelTurnStream<'a> {
        Box::pin(
            stream::once(async move { ModelGateway::complete(self, request).await }).flat_map(
                |res| match res {
                    Ok(response) => {
                        let text = response.message.content.clone();
                        stream::iter(vec![
                            Ok(ModelTurnEvent::TextDelta { text }),
                            Ok(ModelTurnEvent::Completed(response)),
                        ])
                    }
                    Err(err) => stream::iter(vec![Err(err)]),
                },
            ),
        )
    }
}

fn authority() -> AssistantAuthority {
    AssistantAuthority {
        actor_user_id: "bench".into(),
        tenant: TenantScope::default_tenant(),
        permission_version: 1,
        permissions: vec!["*".into()],
        allowed_tools: vec![],
        profile_id: "operator".into(),
        audience: Audience::Operator,
    }
}

fn turn_input(conv: &str, n: usize) -> TurnInput {
    TurnInput {
        authority: authority(),
        conversation_id: conv.into(),
        message: format!("bench-{n}"),
        tenant_product_id: None,
        page_context: None,
        system_prompt: "sys".into(),
        client_turn_id: None,
        append_user: true,
    }
}

fn build_service() -> AssistantTurnService {
    AssistantTurnService::new(
        Arc::new(ScriptedModel),
        ToolRegistry::new(),
        Arc::new(MemoryAssistantAgentStore::new()),
        Arc::new(MemoryAuditSink::new()),
        Arc::new(MemoryModelAttemptStore::new()),
    )
}

fn percentile(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let idx = ((sorted.len() as f64) * p).floor() as usize;
    sorted[idx.min(sorted.len() - 1)]
}

fn run_turns(conversations: usize, turns_each: usize) -> serde_json::Value {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("runtime");
    let latencies = Arc::new(Mutex::new(Vec::<f64>::new()));
    let errors = Arc::new(Mutex::new(0u64));

    rt.block_on(async {
        let mut handles = Vec::new();
        for c in 0..conversations {
            let latencies = Arc::clone(&latencies);
            let errors = Arc::clone(&errors);
            handles.push(tokio::spawn(async move {
                let svc = build_service();
                let conv = format!("bench-c-{c}");
                for t in 0..turns_each {
                    let started = Instant::now();
                    match svc.start_turn(turn_input(&conv, t)).await {
                        Ok(_) => {
                            latencies
                                .lock()
                                .expect("latencies")
                                .push(started.elapsed().as_secs_f64());
                        }
                        Err(_) => {
                            *errors.lock().expect("errors") += 1;
                        }
                    }
                }
            }));
        }
        for h in handles {
            let _ = h.await;
        }
    });

    let mut samples = latencies.lock().expect("latencies").clone();
    samples.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let n = samples.len();
    let err = *errors.lock().expect("errors");
    let total = n as u64 + err;
    serde_json::json!({
        "conversations": conversations,
        "turns_each": turns_each,
        "samples": n,
        "error_count": err,
        "error_rate": if total == 0 { 0.0 } else { (err as f64) / (total as f64) },
        "p50_turn_seconds": percentile(&samples, 0.50),
        "p95_turn_seconds": percentile(&samples, 0.95),
        "store": "memory",
    })
}

fn assistant_turn_bench(c: &mut Criterion) {
    let mut group = c.benchmark_group("assistant_turn");
    group.sample_size(10);
    group.measurement_time(Duration::from_secs(3));
    group.bench_function("memory_1x3", |b| {
        b.iter(|| {
            let summary = run_turns(1, 3);
            assert_eq!(summary["error_count"], 0);
            summary["p95_turn_seconds"].as_f64().unwrap_or(0.0)
        });
    });
    group.finish();
}

criterion_group!(benches, assistant_turn_bench);
criterion_main!(benches);
