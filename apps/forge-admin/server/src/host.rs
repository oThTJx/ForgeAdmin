//! Testable host assembly — orchestrates wiring slices without binding TCP.

use crate::config::AppConfig;
use crate::wiring;
use forge_admin_runtime::{AdminRuntime, AdminUnitOfWork, AuditSink, PermissionPolicy, PgAuditLog};
use forge_auth::{
    default_hasher, PgLoginAttemptStore, PgSessionStore, PgUserDirectory, RedisLoginAttemptStore,
    RedisSessionStore,
};
use forge_data_postgres::PgDatabase;
use forge_kernel::module::ModuleApp;
use forge_kernel::runtime::RuntimeRolePlan;
use forge_module_messaging::{
    AudienceResolverSlot, CampaignStoreSlot, DisabledSmsTransport, EmailTransportSlot,
    InboxStoreSlot, LogEmailTransport, MessagingHttpState, MessagingService, PgCampaignStore,
    PgInboxStore, PgSuppressionStore, RealtimeHub, RealtimeHubSlot, RecipientDirectorySlot,
    SmsTransportSlot, SuppressionStoreSlot,
};
use forge_module_messaging_api::{EmailTransport, SmsTransport};
use forge_module_system::{
    CaptchaSettings, CaptchaStore, PgCaptchaStore, PgCatalog, PgSavedViewStore, RedisCaptchaStore,
    SharedCatalog, SharedHasher, SharedSavedViews, SharedSessions, SharedUsers,
};
use forge_module_system_api::LoginMfaDeps;
use std::sync::Arc;

type AppAdmin = Arc<AdminRuntime<PermissionPolicy>>;

/// Inputs for assembling the product host without serving HTTP.
pub struct HostBuildInput {
    pub config: AppConfig,
    pub database: PgDatabase,
}

/// Assembled host services ready for tests or `app::run` bind/serve.
pub struct BuiltHost {
    pub router: axum::Router,
    pub admin: Arc<AdminRuntime<PermissionPolicy>>,
    pub runtime_roles: crate::runtime::RoleRuntime,
    /// Owned module lifecycle for graceful shutdown in `app::run`.
    pub(crate) module_app: ModuleApp,
}

/// Build services, router, and the sealed ModuleApp lifecycle.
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
    let enterprise = wiring::enterprise_auth::build(&config, &db, session_auth, users_dyn.clone())?;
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

    let platform_secrets = forge_module_integrations::empty_platform_secrets();
    let (
        email_driver,
        sms_driver,
        objects_driver,
        integrations_slots,
        vault_for_wechat,
        integration_catalog,
    ) = if integrations_enabled {
        let pepper = resolve_integrations_pepper(config.integrations_pepper.as_deref(), loopback)?;
        let store: Arc<dyn forge_module_integrations::ConnectionStore> = Arc::new(
            forge_module_integrations::PgConnectionStore::with_pepper(db.clone(), &pepper)
                .map_err(|e| format!("integrations vault: {e}"))?,
        );
        let runtime = wiring::integrations_runtime::IntegrationsRuntime::with_secrets(
            store.clone(),
            email0,
            sms0,
            objects0,
            platform_secrets.clone(),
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
        let config: Arc<dyn forge_module_integrations::IntegrationAdminStore> = Arc::new(
            forge_module_integrations::PgIntegrationAdminStore::new(db.clone(), store.clone()),
        );
        (
            runtime.email_facade(),
            runtime.sms_facade(),
            runtime.objects_facade(),
            Some((store.clone(), apply, config)),
            Some(store),
            Some(
                Arc::new(forge_module_integrations::PgIntegrationCatalog::new(
                    db.clone(),
                )) as Arc<dyn forge_module_integrations_api::IntegrationCatalog>,
            ),
        )
    } else {
        (email0, sms0, objects0, None, None, None)
    };

    let sms_for_member = sms_driver.clone();
    // Build the PG job queue before Module assemble so messaging can satisfy
    // `requires("jobs.queue")` with the same instance workers later claim from.
    let shared_job_queue: Arc<dyn forge_jobs::JobQueue> =
        Arc::new(forge_jobs::PgJobQueue::new(db.clone()));
    let (messaging_slots, messaging_route_parts, messaging_publisher) = if messaging_enabled {
        let audience = Arc::new(wiring::audience::CatalogAudienceResolver::new(
            users.clone(),
            catalog.clone(),
        ));
        let recipients = Arc::new(forge_module_messaging::AttrRecipientDirectory::new(
            users.clone(),
        ));
        let suppressions: Arc<dyn forge_module_messaging::SuppressionStore> =
            Arc::new(PgSuppressionStore::new(db.clone()));
        let publisher = Arc::new(MessagingService::new(
            inbox_store.clone(),
            campaign_store.clone(),
            audience.clone(),
            recipients.clone(),
            suppressions.clone(),
            realtime_hub.clone(),
            Some(shared_job_queue.clone()),
            email_driver.clone(),
            sms_driver.clone(),
        ));
        let publisher_dyn: forge_module_system::SharedPublisher = publisher.clone();
        (
            Some(wiring::modules::MessagingAssembleSlots {
                audience: AudienceResolverSlot(audience),
                inbox: InboxStoreSlot(inbox_store.clone()),
                campaigns: CampaignStoreSlot(campaign_store.clone()),
                recipients: RecipientDirectorySlot(recipients),
                suppressions: SuppressionStoreSlot(suppressions.clone()),
                hub: RealtimeHubSlot(realtime_hub.clone()),
                email: EmailTransportSlot(email_driver),
                sms: SmsTransportSlot(sms_driver),
                job_queue: forge_module_messaging::JobQueueSlot(Some(shared_job_queue.clone())),
            }),
            Some((
                inbox_store.clone(),
                campaign_store.clone(),
                publisher.clone(),
                suppressions,
            )),
            Some(publisher_dyn),
        )
    } else {
        (None, None, None)
    };

    #[cfg(feature = "member")]
    let (member_slots, member_route_parts) = if member_enabled {
        let store: Arc<dyn forge_module_member::MemberStore> =
            Arc::new(forge_module_member::PgMemberStore::new(db.clone()));
        let wechat: Arc<dyn forge_module_member::WeChatLogin> = Arc::new(HostWeChatLogin {
            vault: vault_for_wechat.clone(),
            catalog: integration_catalog.clone(),
        });
        let sms_codes: forge_module_member::SharedSmsCodes =
            Arc::new(forge_module_member::PgSmsCodeStore::new(db.clone()));
        let limiter = Arc::new(forge_module_member::SmsSendLimiter::new(
            20, 40, 10, 40, 600,
        ));
        let route_parts = (
            store.clone(),
            wechat.clone(),
            sms_for_member.clone(),
            sms_codes.clone(),
            limiter,
        );
        (
            Some(wiring::modules::MemberAssembleSlots {
                members: forge_module_member::MemberStoreSlot(store),
                wechat: forge_module_member::WeChatLoginSlot(wechat),
                sms: forge_module_member::MemberSmsSlot(sms_for_member),
                sms_codes: forge_module_member::SmsCodesSlot(sms_codes),
            }),
            Some(route_parts),
        )
    } else {
        (None, None)
    };
    #[cfg(feature = "member")]
    let member_slots = member_slots;
    #[cfg(not(feature = "member"))]
    let _ = (vault_for_wechat, sms_for_member);

    let integrations_route_parts = integrations_slots
        .as_ref()
        .map(|(store, apply, config)| (store.clone(), apply.clone(), config.clone()));
    let mut integrations_slots = integrations_slots.map(|(store, apply, _config)| {
        wiring::modules::IntegrationsAssembleSlots {
            connections: forge_module_integrations::ConnectionStoreSlot(store),
            apply: forge_module_integrations::OptionalApplySlot(Some(apply)),
            config_change: forge_module_integrations::IntegrationConfigChangeSlot(None),
            secrets: forge_module_integrations::platform_secrets_slot(platform_secrets.clone()),
        }
    });

    #[cfg(feature = "module-payment")]
    let payment_slots = {
        let payment_enabled = resolved
            .modules
            .iter()
            .any(|row| row.enable && row.module == forge_module_payment::MODULE_ID);
        if payment_enabled {
            let catalog = integration_catalog
                .clone()
                .ok_or("payment requires integrations application catalog")?;
            let store: Arc<dyn forge_module_payment::PaymentStore> =
                Arc::new(forge_module_payment::PgPaymentStore::new(db.clone()));
            let adapters = Arc::new(
                forge_module_payment_api::PaymentAdapterRegistry::new(Vec::new())
                    .map_err(|error| error.to_string())?,
            );
            let verifiers = Arc::new(
                forge_module_payment_api::PaymentNotificationVerifierRegistry::new(Vec::new())
                    .map_err(|error| error.to_string())?,
            );
            let resolvers = Arc::new(
                forge_module_payment_api::PayableResolverRegistry::new(Vec::new())
                    .map_err(|error| error.to_string())?,
            );
            let runtime = Arc::new(forge_module_payment::PaymentRuntime::empty());
            let loader = Arc::new(forge_module_payment::PaymentRuntimeLoader::new(
                store.clone(),
                catalog.clone(),
                adapters,
                verifiers,
            ));
            for tenant_id in store
                .list_tenant_ids()
                .await
                .map_err(|error| format!("payment tenant discovery: {error}"))?
            {
                loader.reload(&runtime, &tenant_id).await.map_err(|error| {
                    format!("payment runtime snapshot for tenant `{tenant_id}`: {error}")
                })?;
            }
            let service: Arc<dyn forge_module_payment_api::PaymentService> =
                Arc::new(forge_module_payment::DefaultPaymentService::new(
                    store.clone(),
                    runtime.clone(),
                    resolvers,
                    Arc::new(forge_module_payment::SystemPaymentClock),
                    Arc::new(forge_module_payment::UuidPaymentIdGenerator),
                ));
            let webhooks = Arc::new(forge_module_payment::PaymentWebhookService::new(
                store.clone(),
                runtime.clone(),
                Arc::new(forge_module_payment::SystemPaymentClock),
                Arc::new(forge_module_payment::UuidPaymentIdGenerator),
            ));
            Some(forge_module_payment::PaymentAssembleSlots {
                runtime: forge_module_payment::PaymentModuleRuntime {
                    store,
                    runtime,
                    loader,
                    service,
                    webhooks,
                },
            })
        } else {
            None
        }
    };

    #[cfg(feature = "module-payment")]
    let integration_config_change = forge_module_integrations::IntegrationConfigChangeSlot(
        payment_slots.as_ref().map(|slots| {
            Arc::new(HostPaymentConfigChange {
                runtime: slots.runtime.runtime.clone(),
                loader: slots.runtime.loader.clone(),
            }) as Arc<dyn forge_module_integrations::IntegrationConfigChange>
        }),
    );
    #[cfg(not(feature = "module-payment"))]
    let integration_config_change = forge_module_integrations::IntegrationConfigChangeSlot(None);
    if let Some(slots) = integrations_slots.as_mut() {
        slots.config_change = integration_config_change.clone();
    }

    let extra = wiring::modules::ExtraAssembleSlots {
        integration_catalog,
        integrations: integrations_slots,
        #[cfg(feature = "module-payment")]
        payment: payment_slots,
        #[cfg(feature = "member")]
        member: member_slots,
    };

    // Audit sink is created before Module assemble so AI Admin HTTP can audit writes.
    let pg_audit = Arc::new(PgAuditLog::new(db.clone()));
    let audit: Arc<dyn AuditSink> = pg_audit;

    // Shared across AI Module Admin HTTP and assistant/run consumers.
    #[cfg(feature = "module-ai")]
    let ai_runtime = {
        let ai_enabled = resolved
            .modules
            .iter()
            .any(|row| row.enable && row.module == forge_module_ai::MODULE_ID);
        if ai_enabled {
            let ai_section = forge_model::load_ai_profile_value(resolved.ai.as_ref())
                .map_err(|e| format!("[ai] profile: {e}"))?;
            let bootstrap = match ai_section.as_ref() {
                Some(section) if section.enabled => match section.bootstrap_seed_id() {
                    Some("default") => Some(forge_module_ai::AiBootstrapSeed::default_seed()),
                    Some(other) => {
                        return Err(format!("unknown [ai].bootstrap_seed `{other}`"));
                    }
                    None => None,
                },
                _ => None,
            };
            Some(wiring::ai_runtime::build(
                &db,
                platform_secrets.clone(),
                bootstrap,
            )?)
        } else {
            None
        }
    };
    #[cfg(feature = "module-ai")]
    #[cfg_attr(not(feature = "module-assistant"), allow(unused_variables))]
    let shared_ai_gateway: Option<forge_module_ai::SharedAiGateway> =
        ai_runtime.as_ref().map(|rt| Arc::clone(&rt.gateway));
    #[cfg(feature = "module-ai")]
    let ai_slots = ai_runtime
        .as_ref()
        .map(|rt| wiring::modules::AiAssembleSlots {
            secret_store: platform_secrets.clone(),
            gateway: Arc::clone(&rt.gateway),
            audit: audit.clone(),
            snapshot: rt.snapshot.clone(),
            bootstrap: rt.bootstrap.clone(),
            plane: Arc::clone(&rt.plane),
            store: Some(rt.store.clone()),
            credential_pool: Arc::clone(&rt.credential_pool),
        });

    #[cfg(feature = "module-assistant")]
    let assistant_enabled = resolved
        .modules
        .iter()
        .any(|row| row.enable && row.module == forge_module_assistant::MODULE_ID);
    #[cfg(feature = "module-assistant")]
    let assistant_slot = if assistant_enabled {
        if shared_ai_gateway.is_none() {
            return Err(
                "forge.module.assistant requires SharedAiGateway (enable forge.module.ai)"
                    .to_string(),
            );
        }
        Some(
            forge_module_assistant::AssistantRuntimeSlot::new(resolved.assistant.clone())
                .map_err(|e| format!("assistant runtime slot: {e}"))?,
        )
    } else {
        None
    };
    #[cfg(feature = "module-assistant")]
    let assistant_slots =
        assistant_slot
            .as_ref()
            .map(|runtime| wiring::modules::AssistantAssembleSlots {
                runtime: runtime.clone(),
            });

    // assemble = register Contributions → capability catalog preflight.
    let mut modules = wiring::modules::assemble(
        &db,
        &resolved,
        messaging_slots,
        extra,
        #[cfg(feature = "module-ai")]
        ai_slots,
        #[cfg(feature = "module-assistant")]
        assistant_slots,
    )
    .await?;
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
    #[cfg(feature = "module-ai")]
    if let Some(rt) = &ai_runtime {
        rt.publish_after_migrate().await?;
    }
    #[cfg(feature = "module-assistant")]
    if let Some(slot) = &assistant_slot {
        let gateway = shared_ai_gateway.clone().ok_or_else(|| {
            "forge.module.assistant requires SharedAiGateway before initialize".to_string()
        })?;
        slot.initialize(
            &db,
            gateway as Arc<dyn forge_module_ai_api::AiGateway>,
            &modules.capability_catalog,
            audit.clone(),
        )
        .await
        .map_err(|e| format!("assistant runtime initialize: {e}"))?;
    }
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
    #[cfg(feature = "module-assistant")]
    if let Some(slot) = &assistant_slot {
        crate::assistant_host::start(db.clone(), slot.clone(), &mut jobs.role_runtime);
    }
    let storage = wiring::storage::build(&config, &db, objects_driver).await?;

    let uow: Arc<dyn AdminUnitOfWork> = Arc::new(db.clone());
    // Keep a copy for OpenAPI CRUD docs — `build_runtime` consumes the vec.
    let openapi_resources = modules.resources.clone();
    let admin_rt = wiring::admin::build_runtime(
        audit.clone(),
        uow,
        outbox.appender.clone(),
        std::mem::take(&mut modules.resources),
        std::mem::take(&mut modules.providers),
        tenant_mode,
        &config.tenant_unscoped_allow,
    )?;
    let admin_rt = {
        #[allow(unused_mut)]
        let mut admin_rt = admin_rt;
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
        admin_rt
    };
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
    #[cfg(feature = "mcp-http")]
    crate::wiring::mcp_contrib::append(&mut modules.menus, &mut modules.permission_codes);
    #[cfg(feature = "agent-run")]
    crate::wiring::runs_contrib::append(&mut modules.menus, &mut modules.permission_codes);
    let menus = modules.menus.clone();
    let active_owner_ids = wiring::menu_owners::active_menu_owner_ids(&modules.module_ids, &menus);
    let seed_inbox = messaging_enabled.then(|| inbox_store.clone());

    let login_mfa = Arc::new(LoginMfaDeps {
        totp: enterprise.totp.clone(),
        pending: enterprise.mfa_pending.clone(),
        sessions: sessions_dyn.clone(),
        webauthn_creds: enterprise.webauthn_creds.clone(),
    });
    let publisher: forge_module_system::SharedPublisher =
        messaging_publisher.unwrap_or_else(|| Arc::new(wiring::route_mount::NoopMessagePublisher));
    let permission_codes = Arc::new(modules.permission_codes.clone());
    let messaging_http =
        messaging_route_parts.map(|(inbox, campaigns, publisher, suppressions)| {
            MessagingHttpState {
                inbox,
                campaigns,
                publisher,
                suppressions,
                audit: audit.clone(),
            }
        });
    let integrations_http =
        integrations_route_parts
            .as_ref()
            .map(
                |(connections, apply, config)| forge_module_integrations::IntegrationsHttpState {
                    connections: connections.clone(),
                    apply: apply.clone(),
                    config_change: integration_config_change.clone(),
                    audit: audit.clone(),
                    config: config.clone(),
                },
            );
    #[cfg(feature = "member")]
    let (member_public, member_protected) = match member_route_parts {
        Some((members, wechat, sms, codes, limiter)) => (
            Some(forge_module_member::MemberPublicState {
                members: members.clone(),
                sms,
                codes,
                limiter,
                wechat,
            }),
            Some(forge_module_member::MemberProtectedState {
                members,
                audit: audit.clone(),
            }),
        ),
        None => (None, None),
    };
    #[cfg(feature = "mcp-http")]
    let mcp_gateway = crate::http::McpHttpGateway::from_admin(admin.clone(), audit.clone());
    let objects = storage.object_store().clone();
    #[cfg(feature = "agent-run")]
    let runs_gateway = {
        let handles =
            wiring::ai::build_agent_runs(&db, objects.clone(), modules.run_kinds.clone()).await?;
        // Retention workers build their own SharedRunStore in wiring/jobs.
        let _ = handles.shared_store;
        handles.gateway
    };
    let mounted = wiring::route_mount::mount_product_routes(
        modules.public_routes,
        modules.public_catalog,
        modules.protected_routes,
        modules.protected_catalog,
        wiring::route_mount::RouteMountInput {
            auth: auth.clone(),
            users: users_dyn.clone(),
            sessions: sessions_dyn,
            hasher: hasher_bind.clone(),
            catalog: catalog.clone(),
            captchas,
            invalidation,
            audit,
            permission_codes,
            publisher,
            admin: admin.clone(),
            login_mfa,
            totp: enterprise.totp,
            totp_verifier: enterprise.totp_verifier,
            mfa_pending: enterprise.mfa_pending,
            webauthn: enterprise.webauthn,
            webauthn_creds: enterprise.webauthn_creds,
            api_keys: enterprise.api_keys,
            saved_views,
            resources: openapi_resources.clone(),
            storage: Some(storage),
            job_admin: Some(jobs.job_admin),
            messaging: messaging_http,
            integrations: integrations_http,
            realtime: Some(crate::http::RealtimeState {
                hub: realtime_hub,
                policy: Arc::new(config.ws_origins.clone()),
            }),
            #[cfg(feature = "member")]
            member_public,
            #[cfg(feature = "member")]
            member_protected,
            #[cfg(feature = "mcp-http")]
            mcp: Some(crate::http::mcp::McpHttpState {
                gateway: mcp_gateway,
                policy: Arc::new(config.ws_origins.clone()),
            }),
            #[cfg(feature = "agent-run")]
            runs: Some(runs_gateway),
        },
    );

    let http = wiring::http::assemble(wiring::http::AssembleHttpInput {
        config: &config,
        db: &db,
        auth,
        public_routes: mounted.public,
        public_catalog: mounted.public_catalog,
        protected_routes: mounted.protected,
        protected_catalog: mounted.protected_catalog,
        objects,
        job_queue: shared_job_queue,
        messaging_enabled,
        integrations_enabled,
        resources: &openapi_resources,
    })?;

    let run_seeds = config.run_seeds;
    let seed_force = config.seed_force;
    let seed_samples = config.seed_samples;
    let admin_password = config.admin_password.clone();

    let module_app = modules
        .registration
        .finish()
        .map_err(|e| format!("seal module app: {e}"))?;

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
            active_owner_ids,
        })
        .await?;
    }

    Ok(BuiltHost {
        router: http.router,
        admin,
        runtime_roles: jobs.role_runtime,
        module_app,
    })
}

fn resolve_integrations_pepper(
    configured: Option<&str>,
    loopback: bool,
) -> Result<Vec<u8>, String> {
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

#[cfg(feature = "module-payment")]
struct HostPaymentConfigChange {
    runtime: Arc<forge_module_payment::PaymentRuntime>,
    loader: Arc<forge_module_payment::PaymentRuntimeLoader>,
}

#[cfg(feature = "module-payment")]
#[async_trait::async_trait]
impl forge_module_integrations::IntegrationConfigChange for HostPaymentConfigChange {
    async fn apply(&self, tenant_id: Option<&str>) -> Result<(), String> {
        match tenant_id {
            Some(tenant_id) => self
                .loader
                .reload(&self.runtime, tenant_id)
                .await
                .map(|_| ())
                .map_err(|error| error.to_string()),
            None => {
                for tenant_id in self.runtime.tenants().await {
                    self.loader
                        .reload(&self.runtime, &tenant_id)
                        .await
                        .map_err(|error| error.to_string())?;
                }
                Ok(())
            }
        }
    }
}

#[cfg(feature = "member")]
struct HostWeChatLogin {
    vault: Option<Arc<dyn forge_module_integrations::ConnectionStore>>,
    catalog: Option<Arc<dyn forge_module_integrations_api::IntegrationCatalog>>,
}

#[cfg(feature = "member")]
#[async_trait::async_trait]
impl forge_module_member::WeChatLogin for HostWeChatLogin {
    async fn mnp_login(
        &self,
        application_id: &str,
        code: &str,
    ) -> Result<(String, Option<String>), String> {
        let resolved = self
            .resolve_application(application_id, "app_secret")
            .await?;
        if resolved.application.app_type
            != forge_module_integrations_api::IntegrationApplicationType::WechatMiniProgram
        {
            return Err(format!(
                "application `{application_id}` is not a WeChat Mini Program"
            ));
        }
        wiring::providers::wechat_mnp_code2session(
            &resolved.application.app_id,
            &resolved.secret,
            code,
        )
        .await
    }

    async fn oa_login(
        &self,
        application_id: &str,
        code: &str,
    ) -> Result<(String, Option<String>), String> {
        let resolved = self
            .resolve_application(application_id, "app_secret")
            .await?;
        if resolved.application.app_type
            != forge_module_integrations_api::IntegrationApplicationType::WechatOfficialAccount
        {
            return Err(format!(
                "application `{application_id}` is not a WeChat Official Account"
            ));
        }
        wiring::providers::wechat_oa_oauth(&resolved.application.app_id, &resolved.secret, code)
            .await
    }
}

#[cfg(feature = "member")]
impl HostWeChatLogin {
    async fn resolve_application(
        &self,
        application_id: &str,
        field: &str,
    ) -> Result<forge_module_integrations::ApplicationSecret, String> {
        let catalog = self
            .catalog
            .as_deref()
            .ok_or("integration application catalog unavailable")?;
        let store = self
            .vault
            .as_deref()
            .ok_or("integration secret vault unavailable")?;
        let id = forge_module_integrations_api::ApplicationId::parse(application_id)
            .map_err(|error| error.to_string())?;
        let resolved =
            forge_module_integrations::resolve_application_secret(catalog, store, &id, field)
                .await
                .map_err(|error| error.to_string())?;
        if resolved.application.provider != forge_module_integrations_api::ProviderKey::wechat() {
            return Err(format!(
                "application `{application_id}` is not a WeChat application"
            ));
        }
        Ok(resolved)
    }
}
