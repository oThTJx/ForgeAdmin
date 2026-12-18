//! Ignored by default. Run with:
//! `FORGE_DATABASE_URL=postgres://... cargo test -p forge-auth --features postgres -- --ignored`

#![cfg(feature = "postgres")]

use forge_auth::{
    AuthService, PgSessionStore, PgUserDirectory, SessionRecord, SessionStore, TenantBinding,
    UserAccount, UserDirectory, UserStatus,
};
use forge_data::{Executor, Statement, Value};
use forge_data_postgres::PgDatabase;
use forge_kernel::core::AttrMap;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

fn database_url() -> Option<String> {
    std::env::var("FORGE_DATABASE_URL")
        .ok()
        .filter(|s| !s.is_empty())
}

fn stamp() -> String {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos()
        .to_string()
}

/// Create an empty database so schema drift in a shared dev database cannot
/// make this suite lie.
async fn fresh_database(base_url: &str) -> (PgDatabase, String) {
    let name = format!("forge_mfa_test_{}", stamp());
    let (prefix, _) = base_url.rsplit_once('/').expect("database url");
    let admin = PgDatabase::connect(base_url).await.expect("connect admin");
    let _ = admin
        .execute(Statement::new(
            format!("DROP DATABASE IF EXISTS {name} WITH (FORCE)"),
            vec![],
        ))
        .await;
    admin
        .execute(Statement::new(format!("CREATE DATABASE {name}"), vec![]))
        .await
        .expect("create test database");
    let db = PgDatabase::connect(&format!("{prefix}/{name}"))
        .await
        .expect("connect test database");
    (db, name)
}

#[tokio::test]
#[ignore = "requires FORGE_DATABASE_URL"]
async fn postgres_session_keeps_mfa_verification() {
    let url = database_url().expect("FORGE_DATABASE_URL");
    let (db, database) = fresh_database(&url).await;
    let users = Arc::new(PgUserDirectory::new(db.clone()));
    let sessions = Arc::new(PgSessionStore::new(db.clone()));
    users.ensure_schema().await.unwrap();
    sessions.ensure_schema().await.unwrap();

    let id = format!("pg-mfa-{}", stamp());
    users
        .save(UserAccount {
            id: id.clone(),
            username: id.clone(),
            password: "unused".into(),
            status: UserStatus::Active,
            permissions: vec![],
            perm_version: 1,
            deleted: false,
            attrs: AttrMap::new(),
            allowed_entries: vec![],
            locale: "zh-CN".into(),
            is_super_admin: true,
        })
        .await
        .unwrap();

    let mut record = SessionRecord::build(
        format!("tok-{id}"),
        id.clone(),
        vec![],
        1,
        Some("admin".into()),
        0,
        None,
        TenantBinding::Global,
        None,
    )
    .unwrap();
    record.mfa_verified = true;
    sessions.create(record.clone()).await.unwrap();
    let loaded = sessions.get(&record.session_id).await.unwrap().unwrap();
    assert!(
        loaded.mfa_verified,
        "mfa_verified must survive the database round-trip"
    );

    let plain = SessionRecord::build(
        format!("tok2-{id}"),
        id.clone(),
        vec![],
        1,
        Some("admin".into()),
        0,
        None,
        TenantBinding::Global,
        None,
    )
    .unwrap();
    sessions.create(plain.clone()).await.unwrap();
    let loaded = sessions.get(&plain.session_id).await.unwrap().unwrap();
    assert!(!loaded.mfa_verified, "default must stay false");

    let admin = PgDatabase::connect(&url).await.expect("connect admin");
    let _ = admin
        .execute(Statement::new(
            format!("DROP DATABASE IF EXISTS {database} WITH (FORCE)"),
            vec![],
        ))
        .await;
}

#[tokio::test]
#[ignore = "requires FORGE_DATABASE_URL"]
async fn postgres_login_authenticate_and_disable() {
    let url = database_url().expect("FORGE_DATABASE_URL");
    // A shared dev database may predate the `email` column; a dedicated
    // database keeps this suite independent of that drift.
    let (db, database) = fresh_database(&url).await;
    let users = Arc::new(PgUserDirectory::new(db.clone()));
    let sessions = Arc::new(PgSessionStore::new(db.clone()));
    users.ensure_schema().await.unwrap();
    sessions.ensure_schema().await.unwrap();

    // Isolate suite ids.
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let id = format!("pg-auth-{stamp}");
    let username = format!("u-{id}");

    let auth = AuthService::new(users.clone(), sessions.clone());
    let password = auth.hash_password("secret").unwrap();
    users
        .save(UserAccount {
            id: id.clone(),
            username: username.clone(),
            password,
            status: UserStatus::Active,
            permissions: vec!["x".into()],
            perm_version: 1,
            deleted: false,
            attrs: AttrMap::new().set("site", "pg"),
            allowed_entries: vec![],
            locale: "zh-CN".into(),

            is_super_admin: false,
        })
        .await
        .unwrap();

    let session = auth.login(&username, "secret").await.unwrap();
    let (_s, user, identity) = auth.authenticate(&session.session_id).await.unwrap();
    assert_eq!(user.id, id);
    assert_eq!(identity.attrs.get("site"), Some("pg"));

    // Bearer token must be hashed at rest, not stored verbatim.
    let row = db
        .fetch_one(Statement::new(
            "SELECT session_id FROM forge_sessions WHERE user_id = $1",
            vec![Value::String(id.clone())],
        ))
        .await
        .unwrap()
        .unwrap();
    let stored = match row.get("session_id") {
        Some(Value::String(s)) => s.clone(),
        other => panic!("unexpected stored id: {other:?}"),
    };
    assert_ne!(stored, session.session_id);
    assert_eq!(stored.len(), 64, "SHA-256 hex digest expected");

    auth.disable_user(&id).await.unwrap();
    let err = auth.authenticate(&session.session_id).await.unwrap_err();
    let msg = err.to_string();
    assert!(
        msg.contains("session missing") || msg.contains("disabled"),
        "unexpected: {msg}"
    );
    let _ = db
        .execute(Statement::new(
            format!("DROP DATABASE IF EXISTS {database} WITH (FORCE)"),
            vec![],
        ))
        .await;
}
