//! Testable host assembly — orchestrates wiring slices without binding TCP.

use crate::config::AppConfig;
use crate::wiring::{self, di::DiInputs};
use forge_admin_runtime::{AdminRuntime, AdminUnitOfWork, AuditSink, PermissionPolicy, PgAuditLog};
use forge_auth::{
    default_hasher, PgLoginAttemptStore, PgSessionStore, PgUserDirectory, RedisLoginAttemptStore,
    RedisSessionStore,
};
use forge_data_postgres::PgDatabase;
use forge_kernel::di::Container;
use forge_kernel::module::ModuleApp;
use forge_kernel::runtime::RuntimeRolePlan;
use forge_module_messaging::{
    AudienceResolverSlot, CampaignStoreSlot, DisabledSmsTransport, EmailTransportSlot,
    InboxStoreSlot, LogEmailTransport, PgCampaignStore, PgInboxStore, PgSuppressionStore,
    RealtimeHub, RealtimeHubSlot, RecipientDirectorySlot, SmsTransportSlot, SuppressionStoreSlot,
};
use forge_module_messaging_api::{EmailTransport, SmsTransport};
use forge_module_system::{
    CaptchaSettings, CaptchaStore, PgCaptchaStore, PgCatalog, PgSavedViewStore, RedisCaptchaStore,
    SharedCatalog, SharedHasher, SharedSavedViews, SharedSessions, SharedUsers,
};
use forge_web::Router;
use std::sync::Arc;

type AppAdmin = Arc<AdminRuntime<PermissionPolicy>>;

/// Inputs for assembling the product host without serving HTTP.
pub struct HostBuildInput {
    pub config: AppConfig,
    pub database: PgDatabase,
}

/// Assembled host services ready for tests or `app::run` bind/serve.
pub struct BuiltHost {
    pub container: Container,
    pub router: Router,
    pub admin: Arc<AdminRuntime<PermissionPolicy>>,
    pub runtime_roles: crate::runtime::RoleRuntime,
    /// Owned module lifecycle for graceful shutdown in `app::run`.
    pub(crate) module_app: ModuleApp,
}

/// Build services, router, and the unified ModuleApp DI container.
pub async fn build(input: HostBuildInput) -> Result<BuiltHost, String> {
    let HostBuildInput {
        config,
        database: db,
    } = input;
    let loopback = forge_kernel::is_loopback_host(&config.listen.host);
    forge_kernel::install_bind_context(loopback);
    forge_kernel::assert_safe_for_bind(loopback)?;
    let role_plan = RuntimeRolePlan::for_role(config.process_role);

    let users = Arc::new(PgUserDirectory::new(db.clone()));
    let catalog: SharedCatalog = Arc::new(PgCatalog::new(db.clone()));
    let hasher = default_hasher();

    let (session_auth, invalidation, sessions) = match config.redis_url.as_deref() {
        Some(url) => {
            let sessions = Arc::new(
                RedisSessionStore::connect(url, "forge")
                    .await
                    .map_err(|e| format!("redis session store: {e}"))?,
            );
            let attempts = Arc::new(
                RedisLoginAttemptStore::connect(url, "forge")
                    .await
                    .map_err(|e| format!("redis lockout store: {e}"))?,
            );
            wiring::auth::build_auth(
                users.clone(),
                sessions,
                hasher.clone(),
                config.session_ttl,
                attempts,
            )
        }
        None => {
            let sessions = Arc::new(PgSessionStore::new(db.clone()));
            let attempts = Arc::new(PgLoginAttemptStore::new(db.clone()));
            wiring::auth::build_auth(
                users.clone(),
                sessions,
                hasher.clone(),
                config.session_ttl,
                attempts,
            )
        }
    };
    let users_dyn: SharedUsers = users.clone();
    let enterprise = wiring::enterprise_auth::build(
        &config,
        &db,
        session_auth,
        users_dyn.clone(),
    )?;
    let auth = enterprise.auth.clone();
    let tenant_mode = enterprise.tenant_mode;

    let resolved =
        crate::profile::load_boot_profile(config.profile_path.clone(), config.bundles_dir.clone())?;

    let messaging_enabled = resolved
        .modules
        .iter()
        .any(|row| row.enable && row.module == forge_module_messaging::MODULE_ID);
    let integrations_enabled = resolved
        .modules
        .iter()
        .any(|row| row.enable && row.module == forge_module_integrations::MODULE_ID);
    #[cfg(feature = "member")]
    let member_enabled = resolved
        .modules
        .iter()
        .any(|row| row.enable && row.module == forge_module_member::MODULE_ID);
    let inbox_store: Arc<dyn forge_module_messaging::InboxStore> =
        Arc::new(PgInboxStore::new(db.clone()));
    let campaign_store: Arc<dyn forge_module_messaging::CampaignStore> =
        Arc::new(PgCampaignStore::new(db.clone()));
    let realtime_hub = Arc::new(RealtimeHub::new());

    let email0: Arc<dyn EmailTransport> = match &config.smtp {
        Some(smtp) => forge_messaging_smtp::SmtpEmailTransport::shared(smtp)
            .map_err(|e| format!("smtp transport: {e}"))?,
        None => Arc::new(LogEmailTransport),
    };
    let sms0: Arc<dyn SmsTransport> = Arc::new(DisabledSmsTransport::default());
    let objects0 = crate::config::build_object_store(&config).await?;

    let ai_vault = forge_module_integrations::empty_ai_vault();
    let (email_driver, sms_driver, objects_driver, integrations_slots, vault_for_wechat) =
        if integrations_enabled {
            let pepper = resolve_integrations_pepper(
                config.integrations_pepper.as_deref(),
                loopback,
            )?;
            let store: Arc<dyn forge_module_integrations::ConnectionStore> = Arc::new(
                forge_module_integrations::PgConnectionStore::with_pepper(db.clone(), &pepper)
                    .map_err(|e| format!("integrations vault: {e}"))?,
            );
            let runtime = wiring::integrations_runtime::IntegrationsRuntime::with_ai_vault(
                store.clone(),
                email0,
                sms0,
                objects0,
                ai_vault.clone(),
            );
            if let Err(e) = runtime.boot_apply_all().await {
                // Do not abort boot — operators fix vault via Admin; failures are logged
                // and each connection is marked `apply_error` for health/status surfaces.
                tracing::warn!(
                    error = %e,
                    "integrations boot apply incomplete; see connection status"
                );
            }
            let apply: Arc<dyn forge_module_integrations::IntegrationApply> = runtime.clone();
            let payment_events: Arc<dyn forge_module_integrations::PaymentEventStore> =
                Arc::new(forge_module_integrations::PgPaymentEventStore::new(db.clone()));
            (
                runtime.email_facade(),
                runtime.sms_facade(),
                runtime.objects_facade(),
                Some((
                    store.clone(),
                    apply,
                    payment_events,
                    ai_vault.clone(),
                )),
                Some(store),
            )
        } else {
            (email0, sms0, objects0, None, None)
        };

    let sms_for_member = sms_driver.clone();
    // Build the PG job queue before Module assemble so messaging can satisfy
    // `requires("jobs.queue")` with the same instance workers later claim from.
    let shared_job_queue: Arc<dyn forge_jobs::JobQueue> =
        Arc::new(forge_jobs::PgJobQueue::new(db.clone()));
    let messaging_slots = if messaging_enabled {
        let audience = Arc::new(wiring::audience::CatalogAudienceResolver::new(
            users.clone(),
            catalog.clone(),
        ));
        let recipients = Arc::new(wiring::recipients::AttrRecipientDirectory::new(
            users.clone(),
        ));
        let suppressions: Arc<dyn forge_module_messaging::SuppressionStore> =
            Arc::new(PgSuppressionStore::new(db.clone()));
        Some(wiring::modules::MessagingAssembleSlots {
            audience: AudienceResolverSlot(audience),
            inbox: InboxStoreSlot(inbox_store.clone()),
            campaigns: CampaignStoreSlot(campaign_store.clone()),
            recipients: RecipientDirectorySlot(recipients),
            suppressions: SuppressionStoreSlot(suppressions),
            hub: RealtimeHubSlot(realtime_hub.clone()),
            email: EmailTransportSlot(email_driver),
            sms: SmsTransportSlot(sms_driver),
            job_queue: forge_module_messaging::JobQueueSlot(Some(shared_job_queue.clone())),
        })
    } else {
        None
    };

    #[cfg(feature = "member")]
    let (member_slots, payment_member_auth) = if member_enabled {
        let store: Arc<dyn forge_module_member::MemberStore> =
            Arc::new(forge_module_member::PgMemberStore::new(db.clone()));
        let wechat: Arc<dyn forge_module_member::WeChatLogin> =
            Arc::new(HostWeChatLogin {
                vault: vault_for_wechat.clone(),
            });
        let auth: Arc<dyn forge_module_integrations::PaymentMemberAuth> =
            Arc::new(HostPaymentMemberAuth {
                store: store.clone(),
            });
        let sms_codes: forge_module_member::SharedSmsCodes =
            Arc::new(forge_module_member::PgSmsCodeStore::new(db.clone()));
        (
            Some(wiring::modules::MemberAssembleSlots {
                members: forge_module_member::MemberStoreSlot(store),
                wechat: forge_module_member::WeChatLoginSlot(wechat),
                sms: forge_module_member::MemberSmsSlot(sms_for_member),
                sms_codes: forge_module_member::SmsCodesSlot(sms_codes),
            }),
            Some(auth),
        )
    } else {
        (None, None)
    };
    #[cfg(feature = "member")]
    let member_slots = member_slots;
    #[cfg(not(feature = "member"))]
    let payment_member_auth: Option<Arc<dyn forge_module_integrations::PaymentMemberAuth>> = None;
    #[cfg(not(feature = "member"))]
    let _ = (vault_for_wechat, sms_for_member);

    let integrations_slots = match integrations_slots {
        Some((store, apply, payment_events, ai_vault)) => {
            Some(wiring::modules::IntegrationsAssembleSlots {
                connections: forge_module_integrations::ConnectionStoreSlot(store),
                apply: forge_module_integrations::OptionalApplySlot(Some(apply)),
                payment_events: forge_module_integrations::PaymentEventStoreSlot(payment_events),
                payment_member_auth: forge_module_integrations::PaymentMemberAuthSlot(
                    payment_member_auth,
                ),
                payment_job_queue: forge_module_integrations::PaymentJobQueueSlot(Some(
                    shared_job_queue.clone(),
                )),
                ai_vault: forge_module_integrations::AiVaultSlot(ai_vault),
            })
        }
        None => None,
    };

    let extra = wiring::modules::ExtraAssembleSlots {
        integrations: integrations_slots,
        #[cfg(feature = "member")]
        member: member_slots,
    };

    // assemble = register Contributions → capability catalog preflight.
    let mut modules = wiring::modules::assemble(&db, &resolved, messaging_slots, extra).await?;
    let capability_ids: Vec<String> = modules
        .capability_catalog
        .inspect()
        .capabilities
        .iter()
        .map(|c| c.descriptor.id.clone())
        .collect();
    tracing::info!(
        owners = ?modules.migration_owners,
        fragments = modules.migration_fragments.len(),
        capabilities = modules.capability_catalog.len(),
        capability_ids = ?capability_ids,
        "module migration contribution"
    );
    // Side effects only after capability preflight succeeded.
    crate::database::migrations::assert_removal_guard(&db, &modules.migration_owners).await?;
    crate::database::migrations::run_with_fragments(&db, modules.migration_fragments.clone())
        .await?;
    modules
        .registration
        .start()
        .await
        .map_err(|e| format!("start modules: {e}"))?;

    let mut jobs = wiring::jobs::build(
        &db,
        &role_plan,
        modules.job_handlers,
        users_dyn.clone(),
        &config,
        shared_job_queue.clone(),
    )
    .await?;
    // Listener bind (outbox dispatcher) stays after migrate + module start.
    let outbox = wiring::outbox::build(
        &db,
        &role_plan,
        config.event_relay_batch,
        &mut jobs.role_runtime,
    );
    let storage = wiring::storage::build(&config, &db, objects_driver).await?;

    let pg_audit = Arc::new(PgAuditLog::new(db.clone()));
    let audit: Arc<dyn AuditSink> = pg_audit;
    let uow: Arc<dyn AdminUnitOfWork> = Arc::new(db.clone());
    let mut admin_rt = wiring::admin::build_runtime(
        audit.clone(),
        uow,
        outbox.appender.clone(),
        std::mem::take(&mut modules.resources),
        std::mem::take(&mut modules.providers),
        tenant_mode,
        &config.tenant_unscoped_allow,
    )?;
    #[cfg(feature = "orders")]
    {
        let orders_on = resolved
            .modules
            .iter()
            .any(|row| row.enable && row.module == forge_module_orders::MODULE_ID);
        if orders_on {
            let exec: Arc<dyn forge_data::Executor> = Arc::new(db.clone());
            forge_module_orders::register_lifecycle_actions(&mut admin_rt, exec);
        }
    }
    #[cfg(feature = "module-mall")]
    {
        let mall_on = resolved
            .modules
            .iter()
            .any(|row| row.enable && row.module == forge_module_mall::MODULE_ID);
        if mall_on {
            let exec: Arc<dyn forge_data::Executor> = Arc::new(db.clone());
            forge_module_mall::register_actions(&mut admin_rt, exec);
        }
    }
    let admin: AppAdmin = Arc::new(admin_rt);

    let sessions_dyn: SharedSessions = sessions;
    let hasher_bind: SharedHasher = hasher.clone();
    let captcha_store: Arc<dyn CaptchaStore> = match config.redis_url.as_deref() {
        Some(url) => Arc::new(
            RedisCaptchaStore::connect(url, "forge")
                .await
                .map_err(|e| format!("redis captcha: {e}"))?,
        ),
        None => Arc::new(PgCaptchaStore::new(db.clone())),
    };
    let captchas = Arc::new(CaptchaSettings::new(captcha_store, config.captcha_required));
    let saved_views: SharedSavedViews = Arc::new(PgSavedViewStore::new(db.clone()));
    #[cfg(feature = "assistant")]
    crate::wiring::assistant_contrib::append(
        &mut modules.menus,
        &mut modules.permission_codes,
    );
    #[cfg(feature = "assistant")]
    crate::wiring::kb_contrib::append(&mut modules.menus, &mut modules.permission_codes);
    #[cfg(feature = "mcp-http")]
    crate::wiring::mcp_contrib::append(&mut modules.menus, &mut modules.permission_codes);
    #[cfg(feature = "agent-run")]
    crate::wiring::runs_contrib::append(&mut modules.menus, &mut modules.permission_codes);
    let menus = modules.menus.clone();
    let seed_inbox = messaging_enabled.then(|| inbox_store.clone());

    let http = wiring::http::assemble(
        &config,
        &db,
        modules.public_routes,
        modules.protected_routes,
        realtime_hub.clone(),
        messaging_enabled,
        &modules.resources,
    )?;

    let run_seeds = config.run_seeds;
    let seed_force = config.seed_force;
    let seed_samples = config.seed_samples;
    let admin_password = config.admin_password.clone();

    wiring::di::bind_all(
        modules.registration.services_mut(),
        DiInputs {
            config,
            db: db.clone(),
            auth,
            invalidation,
            catalog: catalog.clone(),
            users: users_dyn.clone(),
            sessions: sessions_dyn,
            hasher: hasher_bind.clone(),
            captchas,
            saved_views,
            audit: audit.clone(),
            admin: admin.clone(),
            permission_codes: Arc::new(modules.permission_codes),
            job_admin: jobs.job_admin,
            storage,
            job_queue: shared_job_queue.clone(),
            openapi_value: http.openapi_value,
            http_metrics: http.http_metrics,
            urls: http.urls,
            capability_catalog: modules.capability_catalog.clone(),
            realtime_hub: realtime_hub.clone(),
            totp: enterprise.totp,
            totp_verifier: enterprise.totp_verifier,
            mfa_pending: enterprise.mfa_pending,
            webauthn_creds: enterprise.webauthn_creds,
            webauthn: enterprise.webauthn,
            api_keys: enterprise.api_keys,
            ai_vault,
            #[cfg(feature = "agent-run")]
            run_kinds: modules.run_kinds,
        },
    )
    .await?;

    let module_app = modules
        .registration
        .finish()
        .map_err(|e| format!("seal module DI: {e}"))?;
    let container = module_app.container().clone();

    // Seed after DI seal so SeedContext shares the ModuleApp Container.
    if run_seeds {
        wiring::seeds::run(wiring::seeds::SeedRunInput {
            db: &db,
            admin_password,
            seed_force,
            seed_samples,
            catalog,
            users: users_dyn,
            hasher: hasher_bind,
            inbox: seed_inbox,
            menus,
            container: container.clone(),
        })
        .await?;
    }

    Ok(BuiltHost {
        container,
        router: http.router,
        admin,
        runtime_roles: jobs.role_runtime,
        module_app,
    })
}

fn resolve_integrations_pepper(configured: Option<&str>, loopback: bool) -> Result<Vec<u8>, String> {
    if let Some(raw) = configured {
        let bytes = raw.as_bytes().to_vec();
        if bytes.is_empty() {
            return Err("FORGE_INTEGRATIONS_PEPPER is empty".into());
        }
        return Ok(bytes);
    }
    if loopback {
        tracing::warn!(
            "FORGE_INTEGRATIONS_PEPPER unset; using ephemeral loopback pepper (dev only)"
        );
        return Ok(b"forge-dev-FORGE_INTEGRATIONS_PEPPER-pepper".to_vec());
    }
    Err("FORGE_INTEGRATIONS_PEPPER is required for non-loopback binds".into())
}

#[cfg(feature = "member")]
#[cfg(feature = "member")]
struct HostPaymentMemberAuth {
    store: Arc<dyn forge_module_member::MemberStore>,
}

#[cfg(feature = "member")]
#[async_trait::async_trait]
impl forge_module_integrations::PaymentMemberAuth for HostPaymentMemberAuth {
    async fn require_member_id(&self, bearer_token: &str) -> Result<String, String> {
        let member = self
            .store
            .resolve_session(bearer_token)
            .await?
            .ok_or_else(|| "invalid member session".to_string())?;
        if member.status != "active" {
            return Err("member disabled".into());
        }
        Ok(member.id)
    }
}

#[cfg(feature = "member")]
struct HostWeChatLogin {
    vault: Option<Arc<dyn forge_module_integrations::ConnectionStore>>,
}

#[cfg(feature = "member")]
#[async_trait::async_trait]
impl forge_module_member::WeChatLogin for HostWeChatLogin {
    async fn mnp_login(&self, code: &str) -> Result<(String, Option<String>), String> {
        let Some(store) = &self.vault else {
            return Ok((format!("dev_mnp_{code}"), None));
        };
        let Some(row) = store.get("wechat_mnp").await? else {
            return Ok((format!("dev_mnp_{code}"), None));
        };
        if !row.enabled {
            return Ok((format!("dev_mnp_{code}"), None));
        }
        let app_id = row
            .config_json
            .get("app_id")
            .and_then(|v| v.as_str())
            .ok_or("wechat_mnp.app_id required")?;
        let secret = store
            .secret("wechat_mnp", "app_secret")
            .await?
            .ok_or("wechat_mnp.app_secret required")?;
        wiring::providers::wechat_mnp_code2session(app_id, &secret, code).await
    }

    async fn oa_login(&self, code: &str) -> Result<(String, Option<String>), String> {
        let Some(store) = &self.vault else {
            return Ok((format!("dev_oa_{code}"), None));
        };
        let Some(row) = store.get("wechat_oa").await? else {
            return Ok((format!("dev_oa_{code}"), None));
        };
        if !row.enabled {
            return Ok((format!("dev_oa_{code}"), None));
        }
        let app_id = row
            .config_json
            .get("app_id")
            .and_then(|v| v.as_str())
            .ok_or("wechat_oa.app_id required")?;
        let secret = store
            .secret("wechat_oa", "app_secret")
            .await?
            .ok_or("wechat_oa.app_secret required")?;
        wiring::providers::wechat_oa_oauth(app_id, &secret, code).await
    }
}
