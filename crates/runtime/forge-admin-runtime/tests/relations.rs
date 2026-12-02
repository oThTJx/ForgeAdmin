use forge_admin_runtime::AdminProviderFuture;
use forge_admin_runtime::{
    belongs_to_labeled, has_many_writable, AdminError, AdminPrincipal, AdminRuntime,
    MemoryJsonStore, PermissionPolicy, Record, RecordId, RelationLoadPlan, ResourceDataProvider,
    ResourceDefinition, SecuredQuery, UserQuery,
};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

fn customers_spec() -> forge_admin_runtime::AdminResourceSpec {
    ResourceDefinition::new("customers", "customers.access")
        .action("create", "customers.create")
        .action("update", "customers.update")
        .action("delete", "customers.delete")
        .fields(["id", "owner_id", "name"])
        .into_admin_spec()
}

fn orders_spec() -> forge_admin_runtime::AdminResourceSpec {
    ResourceDefinition::new("orders", "orders.access")
        .action("create", "orders.create")
        .action("update", "orders.update")
        .action("delete", "orders.delete")
        .fields(["id", "owner_id", "customer_id", "title", "amount"])
        .into_admin_spec()
        .relation(belongs_to_labeled(
            "customer_id",
            "customers",
            "id",
            "name",
        ))
        .relation(has_many_writable(
            "line_items",
            "id",
            "line_items",
            "order_id",
        ))
}

fn line_items_spec() -> forge_admin_runtime::AdminResourceSpec {
    ResourceDefinition::new("line_items", "line_items.access")
        .action("create", "line_items.create")
        .action("update", "line_items.update")
        .action("delete", "line_items.delete")
        .fields(["id", "owner_id", "order_id", "sku", "qty"])
        .into_admin_spec()
}

struct CountingStore {
    inner: MemoryJsonStore,
    find_many_calls: AtomicUsize,
}

impl CountingStore {
    fn new() -> Self {
        Self {
            inner: MemoryJsonStore::new(),
            find_many_calls: AtomicUsize::new(0),
        }
    }

    fn insert_json(&self, id: impl Into<String>, data: Value) {
        self.inner.insert_json(id, data);
    }

    fn find_many_calls(&self) -> usize {
        self.find_many_calls.load(Ordering::SeqCst)
    }
}

impl ResourceDataProvider for CountingStore {
    fn list<'a>(&'a self, query: &'a SecuredQuery) -> AdminProviderFuture<'a, forge_admin_runtime::ListPage> {
        self.inner.list(query)
    }

    fn find<'a>(&'a self, id: &'a RecordId) -> AdminProviderFuture<'a, Option<Record>> {
        self.inner.find(id)
    }

    fn find_many<'a>(&'a self, ids: &'a [RecordId]) -> AdminProviderFuture<'a, Vec<Record>> {
        self.find_many_calls.fetch_add(1, Ordering::SeqCst);
        self.inner.find_many(ids)
    }

    fn create(&self, record: Record) -> AdminProviderFuture<'_, ()> {
        self.inner.create(record)
    }

    fn update<'a>(&'a self, record: &'a Record) -> AdminProviderFuture<'a, ()> {
        self.inner.update(record)
    }

    fn delete<'a>(&'a self, id: &'a RecordId) -> AdminProviderFuture<'a, ()> {
        self.inner.delete(id)
    }
}

fn full_admin() -> AdminPrincipal {
    AdminPrincipal::new(
        "alice",
        [
            "customers.access",
            "customers.scope.all",
            "customers.create",
            "customers.update",
            "customers.delete",
            "orders.access",
            "orders.scope.all",
            "orders.create",
            "orders.update",
            "orders.delete",
            "line_items.access",
            "line_items.scope.all",
            "line_items.create",
            "line_items.update",
            "line_items.delete",
        ],
    )
}

fn seeded() -> (
    AdminRuntime<PermissionPolicy>,
    Arc<CountingStore>,
    Arc<MemoryJsonStore>,
    Arc<MemoryJsonStore>,
) {
    let customers = Arc::new(CountingStore::new());
    customers.insert_json(
        "c1",
        json!({"id":"c1","owner_id":"alice","name":"Acme"}),
    );
    customers.insert_json(
        "c2",
        json!({"id":"c2","owner_id":"bob","name":"Beta"}),
    );

    let orders = Arc::new(MemoryJsonStore::new());
    orders.insert_json(
        "o1",
        json!({"id":"o1","owner_id":"alice","customer_id":"c1","title":"PO-1","amount":10}),
    );
    orders.insert_json(
        "o2",
        json!({"id":"o2","owner_id":"alice","customer_id":"c2","title":"PO-2","amount":20}),
    );
    orders.insert_json(
        "o3",
        json!({"id":"o3","owner_id":"alice","customer_id":"c1","title":"PO-3","amount":30}),
    );

    let lines = Arc::new(MemoryJsonStore::new());
    lines.insert_json(
        "l1",
        json!({"id":"l1","owner_id":"alice","order_id":"o1","sku":"A","qty":1}),
    );
    lines.insert_json(
        "l2",
        json!({"id":"l2","owner_id":"bob","order_id":"o1","sku":"B","qty":2}),
    );
    lines.insert_json(
        "l3",
        json!({"id":"l3","owner_id":"alice","order_id":"o2","sku":"C","qty":3}),
    );

    let mut rt = AdminRuntime::new(PermissionPolicy::new());
    rt.register(customers_spec(), customers.clone())
        .expect("customers");
    rt.register(orders_spec(), orders.clone()).expect("orders");
    rt.register(line_items_spec(), lines.clone())
        .expect("line_items");
    (rt, customers, orders, lines)
}

#[tokio::test]
async fn belongs_to_labels_batch_in_one_find_many() {
    let (rt, customers, _, _) = seeded();
    let admin = full_admin();
    let mut page = rt
        .list(&admin, UserQuery::new("orders"))
        .await
        .expect("list");
    assert_eq!(page.items.len(), 3);

    let before = customers.find_many_calls();
    rt.expand_relations(
        &admin,
        "orders",
        &mut page.items,
        &[RelationLoadPlan::new("customer_id")],
    )
    .await
    .expect("expand");
    assert_eq!(customers.find_many_calls() - before, 1);

    let rel = &page.items[0].data["_relations"]["customer_id"];
    assert_eq!(rel["name"], json!("Acme"));
    assert_eq!(rel["label"], json!("Acme"));
    assert_eq!(
        page.items[1].data["_relations"]["customer_id"]["label"],
        json!("Beta")
    );
}

#[tokio::test]
async fn has_many_applies_authz_to_related_records() {
    let (rt, _, _, _) = seeded();
    // Alice can see order o1 (scope all) but only her own line items without scope.all.
    let alice_own = AdminPrincipal::new(
        "alice",
        [
            "orders.access",
            "orders.scope.all",
            "orders.update",
            "line_items.access",
            "line_items.create",
            "line_items.update",
            "line_items.delete",
        ],
    );
    let page = rt
        .list_related(&alice_own, "orders", "o1", "line_items", 50, 0)
        .await
        .expect("list_related");
    assert_eq!(page.total, 1);
    assert_eq!(page.items[0].id.0, "l1");
}

#[tokio::test]
async fn relation_writes_require_parent_and_child_permissions() {
    let (rt, _, _, _) = seeded();
    let no_child_create = AdminPrincipal::new(
        "alice",
        [
            "orders.access",
            "orders.scope.all",
            "orders.update",
            "line_items.access",
            "line_items.scope.all",
            // missing line_items.create
        ],
    );
    let err = rt
        .create_related(
            &no_child_create,
            "orders",
            "o1",
            "line_items",
            Record {
                id: RecordId::new("l9"),
                data: json!({"id":"l9","owner_id":"alice","sku":"Z","qty":1}),
            },
        )
        .await
        .expect_err("deny child create");
    assert_eq!(err, AdminError::Forbidden("action_denied"));

    let no_parent_update = AdminPrincipal::new(
        "alice",
        [
            "orders.access",
            "orders.scope.all",
            // missing orders.update
            "line_items.access",
            "line_items.scope.all",
            "line_items.create",
        ],
    );
    let err = rt
        .create_related(
            &no_parent_update,
            "orders",
            "o1",
            "line_items",
            Record {
                id: RecordId::new("l9"),
                data: json!({"id":"l9","owner_id":"alice","sku":"Z","qty":1}),
            },
        )
        .await
        .expect_err("deny parent update");
    assert_eq!(err, AdminError::Forbidden("action_denied"));

    let ok = full_admin();
    let created = rt
        .create_related(
            &ok,
            "orders",
            "o1",
            "line_items",
            Record {
                id: RecordId::new("l9"),
                data: json!({"id":"l9","owner_id":"alice","sku":"Z","qty":1}),
            },
        )
        .await
        .expect("create");
    assert_eq!(created.data["order_id"], json!("o1"));
}

#[tokio::test]
async fn unauthorized_parent_indistinguishable_from_missing() {
    let (rt, _, _, _) = seeded();
    let bob = AdminPrincipal::new(
        "bob",
        [
            "orders.access",
            // own-scope only — o1 is alice's
            "orders.update",
            "line_items.access",
            "line_items.scope.all",
            "line_items.create",
        ],
    );
    let missing = rt
        .list_related(&bob, "orders", "no-such", "line_items", 50, 0)
        .await
        .expect_err("missing");
    let forbidden = rt
        .list_related(&bob, "orders", "o1", "line_items", 50, 0)
        .await
        .expect_err("out of scope");
    assert_eq!(missing, AdminError::RecordNotFound);
    assert_eq!(forbidden, AdminError::RecordNotFound);
    assert_eq!(missing, forbidden);
}

#[tokio::test]
async fn expand_has_many_embeds_page() {
    let (rt, _, _, _) = seeded();
    let admin = full_admin();
    let mut records = vec![rt
        .view(&admin, "orders", &RecordId::new("o1"))
        .await
        .expect("view")
        .expect("row")];
    rt.expand_relations(
        &admin,
        "orders",
        &mut records,
        &[RelationLoadPlan::new("line_items").with_limit(10)],
    )
    .await
    .expect("expand");
    let total = records[0].data["_relations"]["line_items"]["total"]
        .as_u64()
        .unwrap();
    assert_eq!(total, 2);
}
