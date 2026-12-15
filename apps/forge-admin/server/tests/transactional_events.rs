//! Host transactional outbox wiring. Skips live paths without `FORGE_DATABASE_URL`.

use forge_admin_server::config::parse_event_relay_batch;

#[test]
fn event_relay_batch_zero_rejected() {
    let err = parse_event_relay_batch(Some("0")).expect_err("zero must fail");
    assert!(err.contains("> 0"), "{err}");
}

mod live {
    use forge_admin_runtime::{
        AdminActionSpec, AdminFieldSpec, AdminPrincipal, AdminResourceSpec, AdminRuntime,
        AdminUnitOfWork, PermissionPolicy, Record, RecordId, RecordingOutbox,
        TableResourceProvider,
    };
    use forge_admin_server::database;
    use forge_contracts::capability::TenantScope;
    use forge_data::{Executor, Statement, Transaction, Value};
    use forge_data_postgres::PgDatabase;
    use forge_events::{
        EventDispatcher, EventEnvelope, EventHandler, OutboxRelay, OutboxStore, PgOutboxStore,
    };
    use forge_kernel::core::AttrMap;
    use serde_json::json;
    use std::sync::Arc;

    fn database_url() -> Option<String> {
        std::env::var("FORGE_DATABASE_URL")
            .ok()
            .filter(|s| !s.is_empty())
    }

    fn admin() -> AdminPrincipal {
        AdminPrincipal::new(
            "admin",
            ["demo.access", "demo.create", "demo.update", "demo.delete"],
        )
        .with_entry("admin")
        .with_attrs(AttrMap::new().set("data_scope", "all"))
    }

    fn demo_resource() -> AdminResourceSpec {
        AdminResourceSpec::new("demo", "demo.access")
            .owner("forge.host")
            .entries(["admin"])
            .action(AdminActionSpec::record("create").permission("demo.create"))
            .action(AdminActionSpec::record("update").permission("demo.update"))
            .action(AdminActionSpec::record("delete").permission("demo.delete"))
            .field(AdminFieldSpec::text("id").required().read_only())
            .field(AdminFieldSpec::text("title").required())
    }

    #[tokio::test]
    async fn outbox_failure_rolls_back_create_or_skip() {
        let Some(url) = database_url() else {
            eprintln!("FORGE_DATABASE_URL unset -- explicit Postgres skip");
            return;
        };
        let db = PgDatabase::connect(&url).await.expect("connect");
        database::apply(&db, database::all_module_fragments())
            .await
            .expect("migrate");
        db.execute(Statement::new(
            "CREATE TABLE IF NOT EXISTS demo_tx_evt (
                id text PRIMARY KEY,
                title text NOT NULL
            )",
            vec![],
        ))
        .await
        .expect("create demo table");

        let provider = Arc::new(TableResourceProvider::new(
            Arc::new(db.clone()),
            "demo_tx_evt",
            "id",
            ["id", "title"],
        ));
        let outbox = RecordingOutbox::shared();
        outbox.fail_next_append_in();
        let uow: Arc<dyn AdminUnitOfWork> = Arc::new(db.clone());
        let mut runtime = AdminRuntime::new(PermissionPolicy::new())
            .with_transaction_factory(uow)
            .with_outbox(outbox)
            .expect("factory");
        runtime
            .register(demo_resource(), provider)
            .expect("register");

        let id = format!(
            "tx-evt-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        let err = runtime
            .create(
                &admin(),
                "demo",
                Record {
                    id: RecordId::new(&id),
                    data: json!({
                        "id": id,
                        "title": "rollback-me",
                    }),
                },
            )
            .await
            .expect_err("outbox failure must abort");
        assert!(err.to_string().contains("forced outbox failure"), "{err}");

        let row = db
            .fetch_one(Statement::new(
                "SELECT id FROM demo_tx_evt WHERE id = $1",
                vec![Value::String(id)],
            ))
            .await
            .expect("select");
        assert!(row.is_none(), "row must be absent after outbox failure");
    }

    #[tokio::test]
    async fn successful_relay_marks_published_or_skip() {
        let Some(url) = database_url() else {
            eprintln!("FORGE_DATABASE_URL unset -- explicit Postgres skip");
            return;
        };
        let db = PgDatabase::connect(&url).await.expect("connect");
        database::apply(&db, database::all_module_fragments())
            .await
            .expect("migrate");

        let store = PgOutboxStore::new(&db);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let event = EventEnvelope::new(TenantScope::Global, "demo.created", json!({"ok": true}))
            .with_id(format!("host-relay-{nanos}"));

        let mut tx = db.begin().await.expect("begin");
        forge_data_postgres::append_event_in(&tx, &event)
            .await
            .expect("append");
        tx.commit().await.expect("commit");

        struct OkHandler;
        impl EventHandler for OkHandler {
            fn handle<'a>(&'a self, _: &'a EventEnvelope) -> forge_events::EventFuture<'a, ()> {
                Box::pin(async { Ok(()) })
            }
        }
        let mut dispatcher = EventDispatcher::new();
        dispatcher.subscribe("demo.created", Arc::new(OkHandler));
        let relay = OutboxRelay::new(store.clone(), dispatcher);
        let report = relay.publish_batch(20).await.expect("relay");
        assert!(report.published + report.already_published >= 1);

        let again = store.claim_batch(50).await.expect("claim");
        assert!(
            !again.iter().any(|e| e.id == event.id),
            "published event must not be reclaimed"
        );
    }
}
