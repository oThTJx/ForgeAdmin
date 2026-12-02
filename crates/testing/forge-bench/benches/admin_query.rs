use criterion::{criterion_group, criterion_main, Criterion};
use forge_bench::{list_notes_page, notes_principal, seeded_notes_runtime, BENCH_LIST_ROWS};
use std::time::Duration;
use tokio::runtime::Runtime;

fn admin_list(c: &mut Criterion) {
    let rt = Runtime::new().expect("rt");
    let (runtime, _store) = seeded_notes_runtime(BENCH_LIST_ROWS);
    let principal = notes_principal();

    let mut group = c.benchmark_group("admin_list");
    group.sample_size(10);
    group.measurement_time(Duration::from_secs(3));
    group.bench_function(format!("list_{BENCH_LIST_ROWS}_page50"), |b| {
        b.iter(|| rt.block_on(list_notes_page(&runtime, &principal, 50)));
    });
    group.finish();
}

fn admin_export_import(c: &mut Criterion) {
    let rt = Runtime::new().expect("rt");
    let (runtime, _store) = seeded_notes_runtime(500);
    let principal = notes_principal();

    let mut group = c.benchmark_group("admin_export_import");
    group.sample_size(10);
    group.bench_function("export_500", |b| {
        b.iter(|| {
            rt.block_on(async {
                let mut query = forge_admin_runtime::UserQuery::new("notes");
                query.limit = Some(500);
                forge_admin_runtime::export_bytes(&runtime, &principal, query)
                    .await
                    .expect("export")
                    .len()
            })
        });
    });
    group.finish();
}

criterion_group!(benches, admin_list, admin_export_import);
criterion_main!(benches);
