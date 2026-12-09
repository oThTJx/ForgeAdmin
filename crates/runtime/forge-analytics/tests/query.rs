//! analytics.snapshot timezone + scoped metric tests (Plan 2 Task 11).

use std::collections::BTreeMap;
use std::sync::Arc;

use forge_analytics::{
    day_bounds_unix, timezone_offset_secs, AnalyticsCapabilitySet, AnalyticsRegistry,
    MemoryMetricHandler, MemoryTableStore, MetricContribution,
};
use forge_contracts::analytics::{
    LocalizedText, MetricAgg, MetricDescriptor, MetricUnit, TimeRange,
};
use forge_contracts::capability::{CapabilityInvokeContext, CapabilityPolicy};
use forge_kernel::core::{Identity, ModuleContext};
use serde_json::json;

fn metric(
    id: &str,
    source: &str,
    time_field: &str,
    perm: &str,
    agg: MetricAgg,
    unit: MetricUnit,
) -> MetricDescriptor {
    MetricDescriptor {
        id: id.into(),
        title: LocalizedText::new(id),
        synonyms: Vec::new(),
        unit,
        aggregation: agg,
        time_field: time_field.into(),
        source: source.into(),
        dimensions: Vec::new(),
        filters: Vec::new(),
        policy: CapabilityPolicy {
            policy: format!("{id}.policy"),
            permissions: vec![perm.into()],
            scopes: vec![],
            obligations: vec![],
        },
    }
}

fn ctx_with(perms: &[&str]) -> ModuleContext {
    let mut identity = Identity::default();
    for p in perms {
        identity.attrs.insert(*p, "1");
    }
    ModuleContext {
        identity,
        tenant: None,
        trace_id: "t1".into(),
        actor: forge_kernel::core::ActorKind::User,
    }
}

#[tokio::test]
async fn snapshot_counts_orders_today_in_shanghai_and_shifts_with_utc() {
    // Pick a unix instant: 2024-06-15 02:30 UTC == 10:30 Asia/Shanghai.
    let now_unix = 1_718_419_800_i64;
    let sh_off = timezone_offset_secs("Asia/Shanghai").unwrap();
    let (sh_from, sh_to) = day_bounds_unix(now_unix, sh_off);
    let (utc_from, utc_to) = day_bounds_unix(now_unix, 0);
    assert_ne!(sh_from, utc_from, "timezone day bounds must differ");

    let store = MemoryTableStore::new();
    // Three mall orders inside BOTH Shanghai and UTC civil days.
    for i in 0..3 {
        store.seed_unix(
            "mall_order",
            "created_at",
            utc_from + 3600 + i,
            BTreeMap::from([("total_cents".into(), json!(100))]),
        );
    }
    // User created in the overlapping window → visible in both timezones.
    store.seed_unix("sys_user", "created_at", utc_from + 7200, BTreeMap::new());
    // Boundary: Shanghai civil day but before UTC midnight (outside UTC today).
    let boundary = sh_from + 60;
    assert!(
        boundary >= sh_from && boundary < sh_to && (boundary < utc_from || boundary >= utc_to),
        "boundary must be in Shanghai today and outside UTC today"
    );
    store.seed_unix(
        "mall_order",
        "created_at",
        boundary,
        BTreeMap::from([("total_cents".into(), json!(1))]),
    );

    let metrics = vec![
        metric(
            "mall.orders.count",
            "mall_order",
            "created_at",
            "mall.order.access",
            MetricAgg::Count,
            MetricUnit::Count,
        ),
        metric(
            "system.users.new",
            "sys_user",
            "created_at",
            "users.access",
            MetricAgg::Count,
            MetricUnit::Count,
        ),
        metric(
            "mall.gmv",
            "mall_order",
            "created_at",
            "mall.order.access",
            MetricAgg::sum("total_cents"),
            MetricUnit::Money,
        ),
        metric(
            "distribution.commission",
            "distribution_accrual",
            "accrued_at",
            "distribution.plan.access",
            MetricAgg::sum("commission_cents"),
            MetricUnit::Money,
        ),
    ];

    let handler = Arc::new(MemoryMetricHandler::new(store, metrics.clone()));
    let registry = AnalyticsRegistry::new();
    registry.install(metrics, handler);

    let allowed = ctx_with(&["mall.order.access", "users.access", "analytics.snapshot"]);
    // Unauthorized distribution metric must be absent from descriptor list.
    let listed: Vec<_> = registry
        .descriptors_for(&allowed)
        .into_iter()
        .map(|d| d.id)
        .collect();
    assert!(listed.contains(&"mall.orders.count".into()));
    assert!(listed.contains(&"system.users.new".into()));
    assert!(
        !listed.contains(&"distribution.commission".into()),
        "unauthorized metrics must be absent"
    );

    let set = Arc::new(AnalyticsCapabilitySet::new(registry.clone()));
    let snapshot = set
        .bindings()
        .into_iter()
        .find(|b| b.descriptor().id == "analytics.snapshot")
        .expect("snapshot binding");

    let invoke_ctx = CapabilityInvokeContext {
        identity: allowed.identity.clone(),
        tenant: forge_contracts::capability::TenantScope::SingleTenant,
        trace_id: Some("snap".into()),
        idempotency_key: None,
        run_id: None,
        tool_call_key: None,
    };
    let sh_out = snapshot
        .invoker()
        .invoke(
            invoke_ctx.clone(),
            json!({ "now_unix": now_unix, "timezone": "Asia/Shanghai" }),
        )
        .await
        .expect("shanghai snapshot");
    let sh_metrics = sh_out["metrics"].as_object().expect("metrics obj");
    assert_eq!(sh_metrics["mall.orders.count"]["value"], json!(4)); // 3 + boundary
    assert_eq!(sh_metrics["system.users.new"]["value"], json!(1));
    assert!(
        sh_metrics.get("distribution.commission").is_none(),
        "forbidden metric omitted from snapshot"
    );

    let utc_out = snapshot
        .invoker()
        .invoke(
            invoke_ctx,
            json!({ "now_unix": now_unix, "timezone": "UTC" }),
        )
        .await
        .expect("utc snapshot");
    let utc_metrics = utc_out["metrics"].as_object().expect("metrics obj");
    // Boundary order drops out of UTC civil day → count becomes 3.
    assert_eq!(utc_metrics["mall.orders.count"]["value"], json!(3));
    assert_eq!(utc_metrics["system.users.new"]["value"], json!(1));

    // Explicit range query still works.
    let range = TimeRange::new(sh_from, sh_to, "Asia/Shanghai");
    let direct = registry
        .query(
            &allowed,
            forge_contracts::analytics::MetricQuery {
                metric: "mall.orders.count".into(),
                range,
                dimensions: vec![],
                filters: vec![],
            },
        )
        .expect("direct");
    assert_eq!(direct.value, json!(4));
    assert!(!direct.sql_hash.is_empty());
}

#[test]
fn metric_contribution_wires_handler() {
    let store = MemoryTableStore::new();
    let m = metric(
        "mall.orders.count",
        "mall_order",
        "created_at",
        "mall.order.access",
        MetricAgg::Count,
        MetricUnit::Count,
    );
    let contrib = MetricContribution::new(
        vec![m.clone()],
        Arc::new(MemoryMetricHandler::new(store, vec![m])),
    );
    assert_eq!(contrib.descriptors().len(), 1);
}
