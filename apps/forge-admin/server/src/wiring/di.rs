//! Bind request-time Shared* services into the ModuleApp ContainerBuilder.

use crate::config::{AppConfig, CacheDriver};
use crate::http::{DbPing, MetricsDoc, OpenApiDoc, ReadyDeps};
use forge_admin_runtime::{AdminRuntime, PermissionPolicy, SharedAudit};
use forge_auth::{AuthGateway, SharedAuth};
use forge_cache::{Cache, MemoryCacheStore};
use forge_cache_redis::RedisCacheStore;
use forge_compose::CapabilityCatalog;
use forge_contracts::cache::CacheStore;
use forge_data::Executor;
use forge_data_postgres::PgDatabase;
use forge_kernel::di::ContainerBuilder;
use forge_module_messaging::SharedRealtimeHub;
use forge_module_storage::SharedStorage;
use forge_module_system::{
    SharedApiKeys, SharedCaptchas, SharedCatalog, SharedHasher, SharedInvalidation,
    SharedMfaPending, SharedSavedViews, SharedSessions, SharedTotpStore, SharedTotpVerifier,
    SharedUsers, SharedWebAuthn, SharedWebAuthnCreds,
};
use forge_module_system_api::{LoginMfaDeps, SharedLoginMfa};
use forge_module_task::SharedJobAdmin;
use forge_web::{OriginPolicy, UrlGenerator};
use serde_json::Value;
use std::sync::Arc;

type AppAdmin = Arc<AdminRuntime<PermissionPolicy>>;

pub struct DiInputs {
    pub config: AppConfig,
    pub db: PgDatabase,
    pub auth: SharedAuth,
    pub invalidation: SharedInvalidation,
    pub catalog: SharedCatalog,
    pub users: SharedUsers,
    pub sessions: SharedSessions,
    pub hasher: SharedHasher,
    pub captchas: SharedCaptchas,
    pub saved_views: SharedSavedViews,
    pub audit: SharedAudit,
    pub admin: AppAdmin,
    pub permission_codes: Arc<Vec<String>>,
    pub job_admin: SharedJobAdmin,
    pub storage: SharedStorage,
    pub job_queue: Arc<dyn forge_jobs::JobQueue>,
    pub openapi_value: Value,
    pub http_metrics: Arc<forge_web::Metrics>,
    pub urls: Arc<UrlGenerator>,
    pub capability_catalog: CapabilityCatalog,
    pub realtime_hub: SharedRealtimeHub,
    pub totp: SharedTotpStore,
    pub totp_verifier: SharedTotpVerifier,
    pub mfa_pending: SharedMfaPending,
    pub webauthn_creds: SharedWebAuthnCreds,
    pub webauthn: SharedWebAuthn,
    pub api_keys: SharedApiKeys,
    /// Integrations AI vault HotSwap (always present; empty until openai_compat enabled).
    pub ai_vault: forge_module_integrations::SharedAiVault,
    /// Durable run kinds contributed by enabled Modules (`agent-run` feature).
    #[cfg(feature = "agent-run")]
    pub run_kinds: Vec<String>,
}

/// Bind host + module seams into the open Module registration container (single DI graph).
pub async fn bind_all(b: &mut ContainerBuilder, input: DiInputs) -> Result<(), String> {
    let DiInputs {
        config,
        db,
        auth,
        invalidation,
        catalog,
        users,
        sessions,
        hasher,
        captchas,
        saved_views,
        audit,
        admin,
        permission_codes,
        job_admin,
        storage,
        job_queue,
        openapi_value,
        http_metrics,
        urls,
        capability_catalog: _capability_catalog,
        realtime_hub,
        totp,
        totp_verifier,
        mfa_pending,
        webauthn_creds,
        webauthn,
        api_keys,
        ai_vault,
        #[cfg(feature = "agent-run")]
        run_kinds,
    } = input;

    let auth_for_gateway = auth.clone();
    let auth_for_shared = auth.clone();
    b.bind::<dyn AuthGateway>(move || Ok(auth_for_gateway.clone()))
        .map_err(|e| e.to_string())?;
    b.singleton::<SharedAuth>(move || Ok(auth_for_shared.clone()))
        .map_err(|e| e.to_string())?;
    b.singleton::<SharedCatalog>(move || Ok(catalog.clone()))
        .map_err(|e| e.to_string())?;
    b.singleton::<SharedUsers>(move || Ok(users.clone()))
        .map_err(|e| e.to_string())?;
    let login_mfa: SharedLoginMfa = Arc::new(LoginMfaDeps {
        totp: totp.clone(),
        pending: mfa_pending.clone(),
        sessions: sessions.clone(),
        webauthn_creds: webauthn_creds.clone(),
    });
    b.singleton::<SharedSessions>(move || Ok(sessions.clone()))
        .map_err(|e| e.to_string())?;
    b.singleton::<SharedHasher>(move || Ok(hasher.clone()))
        .map_err(|e| e.to_string())?;
    b.singleton::<SharedCaptchas>(move || Ok(captchas.clone()))
        .map_err(|e| e.to_string())?;
    b.singleton::<SharedRealtimeHub>(move || Ok(realtime_hub.clone()))
        .map_err(|e| e.to_string())?;
    b.singleton::<SharedSavedViews>(move || Ok(saved_views.clone()))
        .map_err(|e| e.to_string())?;
    b.singleton::<SharedInvalidation>(move || Ok(invalidation.clone()))
        .map_err(|e| e.to_string())?;
    b.singleton::<SharedTotpStore>(move || Ok(totp.clone()))
        .map_err(|e| e.to_string())?;
    b.singleton::<SharedTotpVerifier>(move || Ok(totp_verifier.clone()))
        .map_err(|e| e.to_string())?;
    b.singleton::<SharedMfaPending>(move || Ok(mfa_pending.clone()))
        .map_err(|e| e.to_string())?;
    b.singleton::<SharedWebAuthnCreds>(move || Ok(webauthn_creds.clone()))
        .map_err(|e| e.to_string())?;
    b.singleton::<SharedWebAuthn>(move || Ok(webauthn.clone()))
        .map_err(|e| e.to_string())?;
    b.singleton::<SharedApiKeys>(move || Ok(api_keys.clone()))
        .map_err(|e| e.to_string())?;
    b.singleton::<SharedLoginMfa>(move || Ok(login_mfa.clone()))
        .map_err(|e| e.to_string())?;
    let audit_for_di = audit.clone();
    b.singleton::<SharedAudit>(move || Ok(audit_for_di.clone()))
        .map_err(|e| e.to_string())?;
    let admin_for_di = admin.clone();
    b.singleton::<AppAdmin>(move || Ok(admin_for_di.clone()))
        .map_err(|e| e.to_string())?;
    b.singleton::<Arc<Vec<String>>>(move || Ok(permission_codes.clone()))
        .map_err(|e| e.to_string())?;
    b.singleton::<SharedJobAdmin>(move || Ok(job_admin.clone()))
        .map_err(|e| e.to_string())?;
    #[cfg(feature = "agent-run")]
    let run_object_store = storage.object_store().clone();
    let ready_db = db.clone();
    let ready_objects = storage.object_store().clone();
    let ready_queue = job_queue.clone();
    b.singleton::<SharedStorage>(move || Ok(storage.clone()))
        .map_err(|e| e.to_string())?;
    b.singleton::<OpenApiDoc>(move || Ok(OpenApiDoc(openapi_value.clone())))
        .map_err(|e| e.to_string())?;
    forge_web::install_metrics(http_metrics.clone());
    let metrics_for_di = http_metrics.clone();
    let metrics_token = config.metrics_token.clone();
    b.singleton::<MetricsDoc>(move || {
        Ok(MetricsDoc {
            metrics: metrics_for_di.clone(),
            token: metrics_token.clone(),
        })
    })
    .map_err(|e| e.to_string())?;
    let db_for_ready = db.clone();
    b.singleton::<DbPing>(move || Ok(DbPing(db_for_ready.clone())))
        .map_err(|e| e.to_string())?;
    b.singleton::<ReadyDeps>(move || {
        Ok(ReadyDeps {
            db: ready_db.clone(),
            objects: ready_objects.clone(),
            queue: ready_queue.clone(),
        })
    })
    .map_err(|e| e.to_string())?;
    let urls_for_di = urls.clone();
    b.singleton::<Arc<UrlGenerator>>(move || Ok(urls_for_di.clone()))
        .map_err(|e| e.to_string())?;
    let ws_origins = Arc::new(config.ws_origins.clone());
    b.singleton::<Arc<OriginPolicy>>(move || Ok(ws_origins.clone()))
        .map_err(|e| e.to_string())?;

    #[cfg(feature = "mcp-http")]
    {
        let gateway = crate::http::McpHttpGateway::from_admin(admin.clone(), audit.clone());
        b.singleton::<crate::http::McpHttpGateway>(move || Ok(gateway.clone()))
            .map_err(|e| e.to_string())?;
    }

    let (shared_ai, shared_gw) =
        crate::wiring::ai::bind_ai_policy(b, &db, ai_vault.clone()).await?;
    #[cfg(feature = "assistant")]
    crate::wiring::ai::bind_assistant(b, &db, &_capability_catalog, shared_ai, shared_gw).await?;
    #[cfg(not(feature = "assistant"))]
    {
        let _ = (shared_ai, shared_gw);
    }

    #[cfg(feature = "agent-run")]
    crate::wiring::ai::bind_agent_runs(b, &db, run_object_store, run_kinds).await?;

    let optional_cache: Option<Arc<Cache>> = match config.cache_driver {
        CacheDriver::None => None,
        CacheDriver::Memory => {
            let store: Arc<dyn CacheStore> = Arc::new(MemoryCacheStore::new());
            Some(Arc::new(
                Cache::new(config.cache_namespace.clone(), store)
                    .map_err(|e| format!("cache namespace: {e}"))?,
            ))
        }
        CacheDriver::Redis => {
            let url = config
                .redis_url
                .as_deref()
                .ok_or_else(|| "FORGE_CACHE_DRIVER=redis requires FORGE_REDIS_URL".to_string())?;
            let store = RedisCacheStore::connect(url, "forge-cache")
                .await
                .map_err(|e| format!("cache redis: {e}"))?;
            let store: Arc<dyn CacheStore> = Arc::new(store);
            Some(Arc::new(
                Cache::new(config.cache_namespace.clone(), store)
                    .map_err(|e| format!("cache namespace: {e}"))?,
            ))
        }
    };
    if let Some(cache) = optional_cache {
        b.singleton::<Arc<Cache>>(move || Ok(cache.clone()))
            .map_err(|e| e.to_string())?;
    }

    declare_required_deps(b).map_err(|e| e.to_string())?;
    Ok(())
}

/// Required edges checked at `ContainerBuilder::build` (fail before listen).
fn declare_required_deps(b: &mut ContainerBuilder) -> forge_kernel::di::DiResult<()> {
    // Admin CRUD path needs the shared Executor (bound in modules::assemble).
    b.depend::<AppAdmin, dyn Executor>()?;
    b.depend::<SharedAudit, dyn Executor>()?;
    b.depend::<DbPing, dyn Executor>()?;
    // Auth / session seams: sessions and gateway consume the user directory.
    b.depend::<SharedAuth, SharedUsers>()?;
    b.depend::<SharedSessions, SharedUsers>()?;
    b.depend::<SharedInvalidation, SharedSessions>()?;
    // Job admin and storage are host-required once bound (not optional drivers).
    b.depend::<SharedJobAdmin, dyn Executor>()?;
    Ok(())
}
