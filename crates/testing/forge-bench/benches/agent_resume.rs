use criterion::{criterion_group, criterion_main, Criterion};
use forge_contracts::agent::AgentRunState;
use std::time::Duration;

fn agent_serialize_resume(c: &mut Criterion) {
    let state = AgentRunState::new("run-1", "conv-1", "hello bench", Vec::new());
    let bytes = state.to_json().expect("serialize");

    let mut group = c.benchmark_group("agent_resume");
    group.sample_size(50);
    group.measurement_time(Duration::from_secs(2));
    group.bench_function("to_json", |b| {
        b.iter(|| state.to_json().expect("ser").len());
    });
    group.bench_function("from_json_resume", |b| {
        b.iter(|| {
            let restored = AgentRunState::from_json(&bytes).expect("de");
            restored.run_id.clone()
        });
    });
    group.finish();
}

criterion_group!(benches, agent_serialize_resume);
criterion_main!(benches);
