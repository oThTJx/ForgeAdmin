//! Testable host assembly — orchestrates wiring slices without binding TCP.

use crate::config::{AppConfig, TenantMode};
use crate::wiring;
use forge_admin_runtime::{AdminRuntime, AdminUnitOfWork, AuditSink, PermissionPolicy, PgAuditLog};
use forge_auth::{
    default_hasher, PgLoginAttemptStore, PgSessionStore, PgUserDirectory, RedisLoginAttemptStore,
    RedisSessionStore,
};
use forge_compose::ResolvedProfile;
use forge_data_postgres::PgDatabase;
use forge_kernel::core::{with_tenant, TenantContext, TenantId};
use forge_kernel::module::ModuleApp;
use forge_kernel::runtime::RuntimeRolePlan;
use forge_module_messaging::{
    DisabledSmsTransport, LogEmailTransport, MessagingHttpState, MessagingService, PgCampaignStore,
    PgInboxStore, PgSuppressionStore, RealtimeHub,
};
use forge_module_messaging_api::{EmailTransport, SmsTransport};
use forge_module_system::{
    AppCatalog, CaptchaSettings, CaptchaStore, PgCaptchaStore, PgCatalog,
    PgSavedViewStore, RedisCaptchaStore, SharedCatalog, SharedHasher,
    SharedSavedViews, SharedSessions, SharedUsers,
};
use forge_module_system_api::LoginMfaDeps;
use forge_storage::ObjectStoreRegistry;
use std::sync::Arc;

type AppAdmin = Arc<AdminRuntime<PermissionPolicy>>;

/// Inputs for assembling the product host without serving HTTP.
pub struct HostBuildInput {
    pub config: AppConfig,
    pub database: PgDatabase,
    /// Resolved exactly once at process startup and shared with assembly.
    pub profile: ResolvedProfile,
}

/// Assembled host services ready for tests or `app::run` bind/serve.
pub struct BuiltHost {
    pub router: axum::Router,
    pub admin: Arc<AdminRuntime<PermissionPolicy>>,
    pub runtime_roles: crate::runtime::RoleRuntime,
    /// Owned module lifecycle for graceful shutdown in `app::run`.
    pub(crate) module_app: ModuleApp,
}

/// Boot validation: the product catalog is the only session scope, so a host
/// without a single product could bind no login in any tenant mode — fail
/// closed at boot instead of silently serving a product-less deployment.
fn require_product_catalog(
    products: &[forge_module_system::Product],
    tenant_mode: TenantMode,
) -> Result<(), String> {
    if products.is_empty() {
        let mode = match tenant_mode {
            TenantMode::Single => "single-tenant",
            TenantMode::Multi => "multi-tenant",
        };
        return Err(format!(
            "product catalog is empty ({mode} mode): ship at least one product in \
             products.toml (or FORGE_PRODUCTS_FILE)"
        ));
    }
    Ok(())
}

/// Build services, router, and the sealed ModuleApp lifecycle.
pub async fn build(input: HostBuildInput) -> Result<BuiltHost, String> {
    let HostBuildInput {
        config,
        database: db,
        profile: resolved,
    } = input;
    let loopback = forge_kernel::is_loopback_host(&config.listen.host);
    forge_kernel::install_bind_context(loopback);
    forge_kernel::assert_safe_for_bind(loopback)?;
    let role_plan = RuntimeRolePlan::for_role(config.process_role);
    let pg_audit = Arc::new(PgAuditLog::new(db.clone()));
    let audit: Arc<dyn AuditSink> = pg_audit;
    // One settings service for Admin HTTP + host consumers; its typed key
    // registry is hydrated from Module contributions during assemble.
    let settings_service = Arc::new(forge_module_settings::SettingsService::new(
        forge_module_settings::ExecutorSettingsStore::shared(Arc::new(db.clone())),
        audit.clone(),
    ));
    let activation_backend: Arc<dyn forge_module_system::ActivationBackend> =
        Arc::new(forge_module_system::PgActivationBackend::new(db.clone()));
    let invites = forge_module_system::PlatformInviteLedger::shared_with_backend(
        activation_backend,
        config
            .mfa_pepper
            .as_deref()
            .unwrap_or("forge-platform-invite-dev")
            .as_bytes(),
    );

    let users = Arc::new(PgUserDirectory::new(db.clone()));
    let pg_catalog = Arc::new(PgCatalog::new(db.clone()));
    // Usage events from outlets persist through the same catalog handle.
    crate::wiring::usage_sink::install(pg_catalog.clone());
    // Opt-in per-key request limiting for authenticated admin traffic.
    let rpm = std::env::var("FORGE_ADMIN_RATE_LIMIT_RPM")
        .ok()
        .and_then(|raw| raw.trim().parse::<u32>().ok())
        .unwrap_or(0);
    crate::wiring::rate_limit::install_from_rpm(rpm);
    // Opt-in webhook delivery loop (no secret means no traffic).
    let _ = crate::wiring::webhook::spawn_if_configured(db.clone());
    let catalog: SharedCatalog = pg_catalog;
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

    let messaging_enabled = resolved
        .modules
        .iter()
        .any(|row| row.enable && row.module == forge_module_messaging::MODULE_ID);
    let integrations_enabled = resolved
        .modules
        .iter()
        .any(|row| row.enable && row.module == forge_module_integrations::MODULE_ID);
    let member_enabled = {
        #[cfg(feature = "member")]
        {
            resolved
                .modules
                .iter()
                .any(|row| row.enable && row.module == forge_module_member::MODULE_ID)
        }
        #[cfg(not(feature = "member"))]
        {
            false
        }
    };
    let verification_pepper = crate::config::resolve_verification_pepper(
        config.verification_pepper.as_deref(),
        loopback,
    )?;
    let verification_policies: Arc<
        dyn forge_module_integrations::verification_policy::VerificationPolicyStore,
    > = Arc::new(forge_module_integrations::PgVerificationPolicyStore::new(
        db.clone(),
    ));
    let verification_inbox: Arc<
        dyn forge_module_integrations::verification_policy::VerificationTestInbox,
    > = Arc::new(
        forge_module_integrations::PgVerificationTestInbox::with_pepper(
            db.clone(),
            &verification_pepper,
        )
        .map_err(|error| format!("verification test inbox: {error}"))?,
    );
    let inbox_store: Arc<dyn forge_module_messaging::InboxStore> =
        Arc::new(PgInboxStore::new(db.clone()));
    let campaign_store: Arc<dyn forge_module_messaging::CampaignStore> =
        Arc::new(PgCampaignStore::new(db.clone()));
    let realtime_hub = Arc::new(RealtimeHub::new());
    let unsubscribe_signer = wiring::messaging_runtime::resolve_unsubscribe_signer(
        config.messaging_unsubscribe_key.as_deref(),
        config.public_url.as_deref(),
        loopback,
    )?;
    let optouts: Arc<dyn forge_module_messaging::OptoutStore> =
        Arc::new(forge_module_messaging::PgOptoutStore::new(db.clone()));
    let messaging_runtime =
        wiring::messaging_runtime::MessagingRuntime::new(&db, unsubscribe_signer, optouts);

    let email0: Arc<dyn EmailTransport> = match &config.smtp {
        Some(smtp) => forge_messaging_smtp::SmtpEmailTransport::shared(
            smtp,
            messaging_runtime.templates.clone(),
        )
        .map_err(|e| format!("smtp transport: {e}"))?,
        None => Arc::new(LogEmailTransport),
    };
    let email_verification_live: Arc<dyn forge_module_messaging_api::VerificationDelivery> =
        match &config.smtp {
            Some(smtp) => forge_messaging_smtp::SmtpEmailTransport::shared(
                smtp,
                messaging_runtime.templates.clone(),
            )
            .map_err(|e| format!("smtp verification transport: {e}"))?,
            None => Arc::new(
                wiring::verification_delivery::DisabledVerificationDelivery::new(
                    forge_module_messaging_api::VerificationChannel::Email,
                    "SMTP verification delivery is not configured",
                ),
            ),
        };
    let sms_verification_live: Arc<dyn forge_module_messaging_api::VerificationDelivery> = Arc::new(
        wiring::verification_delivery::DisabledVerificationDelivery::new(
            forge_module_messaging_api::VerificationChannel::Sms,
            "SMS verification delivery is not configured",
        ),
    );
    let sms0: Arc<dyn SmsTransport> = Arc::new(DisabledSmsTransport::default());
    let storage_defaults = wiring::integrations_runtime::StorageRuntimeDefaults {
        local_root: config.storage_local_root.clone(),
        upload_signing_key: config.storage_upload_signing_key.clone(),
    };
    let object_registry = Arc::new(ObjectStoreRegistry::new());
    let (local_store, local_backend) =
        wiring::integration_drivers::build_local_from_defaults(&storage_defaults.local_root)?;
    object_registry.register(local_backend.clone(), local_store);
    object_registry
        .activate(local_backend)
        .map_err(|error| error.to_string())?;
    let objects0 = object_registry.facade();
    let mut integrations_runtime = None;

    // Durable ciphertext rows + env fallback, then sealed by the AEAD envelope.
    let platform_secrets = crate::wiring::secret_envelope::wrap(
        forge_module_integrations::platform_secrets_with_db(db.clone()),
    );
    let (
        email_driver,
        sms_driver,
        email_verification_driver,
        sms_verification_driver,
        _objects_driver,
        integrations_slots,
        vault_for_wechat,
        integration_catalog,
    ) = if integrations_enabled {
        let pepper = crate::config::resolve_integrations_pepper(
            config.integrations_pepper.as_deref(),
            loopback,
        )?;
        let store: Arc<dyn forge_module_integrations::ConnectionStore> = Arc::new(
            forge_module_integrations::PgConnectionStore::with_pepper(db.clone(), &pepper)
                .map_err(|e| format!("integrations vault: {e}"))?,
        );
        let runtime = wiring::integrations_runtime::IntegrationsRuntime::with_verification_secrets(
            store.clone(),
            email0,
            sms0,
            email_verification_live,
            sms_verification_live,
            storage_defaults,
            object_registry.clone(),
            platform_secrets.clone(),
            messaging_runtime.templates.clone(),
        );
        integrations_runtime = Some(runtime.clone());
        let apply: Arc<dyn forge_module_integrations::IntegrationApply> = runtime.clone();
        let config: Arc<dyn forge_module_integrations::IntegrationAdminStore> = Arc::new(
            forge_module_integrations::PgIntegrationAdminStore::new(db.clone(), store.clone()),
        );
        (
            runtime.email_facade(),
            runtime.sms_facade(),
            runtime.email_verification_facade(),
            runtime.sms_verification_facade(),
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
        (
            email0,
            sms0,
            email_verification_live,
            sms_verification_live,
            objects0,
            None,
            None,
            None,
        )
    };
    let email_verification: Arc<dyn forge_module_messaging_api::VerificationDelivery> = Arc::new(
        wiring::verification_delivery::PolicyVerificationDelivery::new(
            forge_module_messaging_api::VerificationChannel::Email,
            email_verification_driver,
            verification_policies.clone(),
            verification_inbox.clone(),
        ),
    );
    let sms_verification: Arc<dyn forge_module_messaging_api::VerificationDelivery> = Arc::new(
        wiring::verification_delivery::PolicyVerificationDelivery::new(
            forge_module_messaging_api::VerificationChannel::Sms,
            sms_verification_driver,
            verification_policies.clone(),
            verification_inbox.clone(),
        ),
    );

    // Build the PG job queue before Module assemble so messaging can satisfy
    // `requires("jobs.queue")` with the same instance workers later claim from.
    let shared_job_queue: Arc<dyn forge_jobs::JobQueue> =
        Arc::new(forge_jobs::PgJobQueue::new(db.clone()));
    // Member store is created before messaging so KindDispatchDirectory can wrap it.
    #[cfg(feature = "member")]
    let early_member_store: Option<forge_module_member::SharedMembers> = if member_enabled {
        Some(Arc::new(forge_module_member::PgMemberStore::new(
            db.clone(),
        )))
    } else {
        None
    };
    #[cfg(not(feature = "member"))]
    let early_member_store: Option<()> = None;
    let _ = &early_member_store;

    let (messaging_slots, messaging_route_parts, messaging_publisher) = if messaging_enabled {
        let audience = Arc::new(wiring::audience::CatalogAudienceResolver::new(
            users.clone(),
            catalog.clone(),
        ));
        let operator_dir: Arc<dyn forge_module_messaging_api::RecipientDirectory> = Arc::new(
            forge_module_messaging::AttrRecipientDirectory::new(users.clone()),
        );
        #[cfg(feature = "member")]
        let recipients: Arc<dyn forge_module_messaging_api::RecipientDirectory> =
            if let Some(store) = early_member_store.clone() {
                Arc::new(forge_module_messaging::KindDispatchDirectory::new(
                    operator_dir,
                    wiring::member_drivers::directory(store),
                ))
            } else {
                operator_dir
            };
        #[cfg(not(feature = "member"))]
        let recipients = operator_dir;
        let suppressions: Arc<dyn forge_module_messaging::SuppressionStore> =
            Arc::new(PgSuppressionStore::new(db.clone()));
        let messaging_idempotency: Arc<dyn forge_module_messaging::IdempotencyStore> =
            Arc::new(forge_module_messaging::PgIdempotencyStore::new(db.clone()));
        let messaging_snapshot: Arc<dyn forge_module_messaging::RecipientSnapshotStore> = Arc::new(
            forge_module_messaging::PgRecipientSnapshotStore::new(db.clone()),
        );
        let publisher = Arc::new(MessagingService::new(
            forge_module_messaging::MessagingServiceDeps {
                inbox: inbox_store.clone(),
                campaigns: campaign_store.clone(),
                audience: audience.clone(),
                recipients: recipients.clone(),
                suppressions: suppressions.clone(),
                hub: realtime_hub.clone(),
                queue: Some(shared_job_queue.clone()),
                email: email_driver.clone(),
                sms: sms_driver.clone(),
                idempotency: messaging_idempotency.clone(),
                snapshot: messaging_snapshot.clone(),
                templates: messaging_runtime.templates.clone(),
                template_store: messaging_runtime.template_store.clone(),
                policy: messaging_runtime.policy.clone(),
            },
        ));
        let publisher_dyn: forge_module_system::SharedPublisher = publisher.clone();
        (
            Some(wiring::modules::MessagingAssembleSlots {
                publisher: forge_module_messaging::MessagingPublisherSlot(publisher.clone()),
                idempotency: forge_module_messaging::IdempotencyStoreSlot(messaging_idempotency),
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
    let (member_slots, payment_payer_link, member_route_parts) = if member_enabled {
        let store = early_member_store.expect("member store when member_enabled");
        let payer_link = wiring::member_drivers::payer_link(store.clone());
        let wechat = wiring::member_drivers::wechat_login(
            vault_for_wechat.clone(),
            integration_catalog.clone(),
        );
        let verification_service = Arc::new(forge_module_member::VerificationService::new(
            forge_module_member::verification::VerificationSecret::new(&verification_pepper),
            Arc::new(forge_module_member::PgVerificationChallengeStore::new(
                db.clone(),
            )),
            Arc::new(forge_module_member::PgVerificationRateLimitStore::new(
                db.clone(),
            )),
            email_verification.clone(),
            sms_verification.clone(),
            store.clone(),
        ));
        let client_address: Arc<dyn forge_module_member::ClientAddressResolver> = Arc::new(
            forge_module_member::DefaultClientAddressResolver::new(config.trust_forwarded),
        );
        let route_parts = (
            store.clone(),
            wechat.clone(),
            forge_module_member::VerificationServiceSlot(verification_service.clone()),
            client_address,
        );
        (
            Some(wiring::modules::MemberAssembleSlots {
                members: forge_module_member::MemberStoreSlot(store),
                wechat: forge_module_member::WeChatLoginSlot(wechat),
                verification: forge_module_member::VerificationServiceSlot(verification_service),
            }),
            Some(payer_link),
            Some(route_parts),
        )
    } else {
        (None, None, None)
    };
    #[cfg(feature = "member")]
    let member_slots = member_slots;
    #[cfg(not(feature = "member"))]
    let _ = vault_for_wechat;
    #[cfg(all(feature = "member", feature = "module-payment"))]
    let payment_payer_link = payment_payer_link;
    #[cfg(all(feature = "member", not(feature = "module-payment")))]
    let _ = payment_payer_link;
    #[cfg(not(feature = "member"))]
    let payment_payer_link: Option<Arc<dyn forge_module_payment_api::PaymentPayerLink>> = None;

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
            let payer_link = payment_payer_link
                .clone()
                .ok_or("payment requires payer.auth (enable forge.module.member)")?;
            let catalog = integration_catalog
                .clone()
                .ok_or("payment requires integrations application catalog")?;
            let store: Arc<dyn forge_module_payment::PaymentStore> =
                Arc::new(forge_module_payment::PgPaymentStore::new(db.clone()));
            #[allow(unused_mut)]
            let mut provider_factories: Vec<
                Arc<dyn forge_module_payment_api::PaymentProviderFactory>,
            > = Vec::new();
            #[cfg(feature = "payment-wechat")]
            {
                let vault = vault_for_wechat
                    .clone()
                    .ok_or("payment-wechat requires the integrations secret vault")?;
                provider_factories.push(wiring::payment_wechat::factory(
                    vault,
                    config.public_url.clone(),
                ));
            }
            #[cfg(feature = "payment-alipay")]
            {
                let vault = vault_for_wechat
                    .clone()
                    .ok_or("payment-alipay requires the integrations secret vault")?;
                provider_factories.push(wiring::payment_alipay::factory(
                    vault,
                    config.public_url.clone(),
                ));
            }
            let factories = Arc::new(
                forge_module_payment_api::PaymentProviderFactoryRegistry::new(provider_factories)
                    .map_err(|error| error.to_string())?,
            );
            #[allow(unused_mut)]
            let mut resolver_impls: Vec<
                Arc<dyn forge_module_payment_api::PayableResolver>,
            > = Vec::new();
            #[cfg(feature = "module-mall")]
            if resolved
                .modules
                .iter()
                .any(|row| row.enable && row.module == forge_module_mall::MODULE_ID)
            {
                resolver_impls.push(Arc::new(
                    forge_module_mall::payment_bridge::MallPayableResolver::new(
                        forge_module_mall::PgCommerceStore::shared(db.clone()),
                    ),
                ));
            }
            let resolvers = Arc::new(
                forge_module_payment_api::PayableResolverRegistry::new(resolver_impls)
                    .map_err(|error| error.to_string())?,
            );
            #[allow(unused_mut)]
            let mut sink_impls: Vec<
                Arc<dyn forge_module_payment_api::PaymentSettlementSink>,
            > = Vec::new();
            #[cfg(feature = "module-mall")]
            if resolved
                .modules
                .iter()
                .any(|row| row.enable && row.module == forge_module_mall::MODULE_ID)
            {
                let sink = forge_module_mall::payment_bridge::MallSettlementSink::new(
                    forge_module_mall::PgCommerceStore::shared(db.clone()),
                );
                sink_impls.push(Arc::new(sink));
            }
            let sinks = Arc::new(
                forge_module_payment_api::SettlementSinkRegistry::new(sink_impls)
                    .map_err(|error| error.to_string())?,
            );
            let runtime = Arc::new(forge_module_payment::PaymentRuntime::empty());
            let loader = Arc::new(forge_module_payment::PaymentRuntimeLoader::new(
                store.clone(),
                catalog.clone(),
                factories,
            ));
            let rate_limiter: Arc<dyn forge_module_payment::PaymentRateLimiter> =
                Arc::new(forge_module_payment::PgPaymentRateLimiter::new(
                    db.clone(),
                    Arc::new(forge_module_payment::SystemPaymentClock),
                ));
            let concrete = Arc::new(
                forge_module_payment::DefaultPaymentService::new(
                    store.clone(),
                    runtime.clone(),
                    payer_link.clone(),
                    resolvers,
                    Arc::new(forge_module_payment::SystemPaymentClock),
                    Arc::new(forge_module_payment::UuidPaymentIdGenerator),
                )
                .with_rate_limiter(rate_limiter.clone()),
            );
            let service: Arc<dyn forge_module_payment_api::PaymentService> = concrete.clone();
            let operator: Arc<dyn forge_module_payment_api::PaymentOperatorService> = concrete;
            let reconciler = Arc::new(forge_module_payment::PaymentReconciler::new(
                store.clone(),
                runtime.clone(),
            ));
            let recovery = Arc::new(
                forge_module_payment::PaymentRecovery::new(store.clone(), shared_job_queue.clone())
                    .with_rate_limiter(rate_limiter.clone()),
            );
            let webhooks = Arc::new(
                forge_module_payment::PaymentWebhookService::new(
                    store.clone(),
                    runtime.clone(),
                    Arc::new(forge_module_payment::SystemPaymentClock),
                    Arc::new(forge_module_payment::UuidPaymentIdGenerator),
                )
                .with_operator(operator.clone())
                .with_rate_limiter(rate_limiter),
            );
            Some(forge_module_payment::PaymentAssembleSlots {
                runtime: forge_module_payment::PaymentModuleRuntime {
                    store,
                    runtime,
                    loader,
                    reconciler,
                    recovery,
                    jobs: shared_job_queue.clone(),
                    service,
                    operator,
                    webhooks,
                    payer_link,
                    sinks,
                    audit: audit.clone(),
                    tenant_scoped: tenant_mode == TenantMode::Multi,
                },
            })
        } else {
            None
        }
    };

    #[cfg(feature = "module-payment")]
    let payment_runtime_bootstrap = payment_slots.as_ref().map(|slots| {
        (
            slots.runtime.store.clone(),
            slots.runtime.runtime.clone(),
            slots.runtime.loader.clone(),
        )
    });

    #[cfg(feature = "module-payment")]
    let integration_config_change = forge_module_integrations::IntegrationConfigChangeSlot(
        payment_slots.as_ref().map(|slots| {
            wiring::payment_config::config_change(
                slots.runtime.store.clone(),
                slots.runtime.runtime.clone(),
                slots.runtime.loader.clone(),
            )
        }),
    );
    #[cfg(not(feature = "module-payment"))]
    let integration_config_change = forge_module_integrations::IntegrationConfigChangeSlot(None);
    if let Some(slots) = integrations_slots.as_mut() {
        slots.config_change = integration_config_change.clone();
    }

    #[cfg(all(feature = "module-mall", feature = "module-payment"))]
    let mall_refund_gateway: Option<Arc<dyn forge_module_mall::RefundGateway>> =
        payment_slots.as_ref().map(|slots| {
            Arc::new(
                forge_module_mall::payment_bridge::MallPaymentRefundGateway::new(
                    slots.runtime.operator.clone(),
                ),
            ) as Arc<dyn forge_module_mall::RefundGateway>
        });
    #[cfg(all(feature = "module-mall", not(feature = "module-payment")))]
    let mall_refund_gateway: Option<Arc<dyn forge_module_mall::RefundGateway>> = None;

    let feature_gate = Arc::new(crate::wiring::feature_gate::HostFeatureGate::new());
    #[cfg(feature = "module-distribution")]
    let distribution_network =
        if resolved.modules.iter().any(|row| {
            row.enable && row.module == forge_module_distribution::DISTRIBUTION_MODULE_ID
        }) {
            Some(wiring::modules::DistributionNetworkSlots {
                service: forge_module_distribution::api::SharedMemberDistribution(
                    forge_module_distribution::PgMemberDistribution::shared(db.clone()),
                ),
                audit: audit.clone(),
                tenant_scoped: config.tenant_mode == TenantMode::Multi,
                member_enabled,
                feature_gate: Some(feature_gate.clone()),
            })
        } else {
            None
        };

    #[cfg(feature = "module-cms")]
    let cms_slots = if resolved
        .modules
        .iter()
        .any(|row| row.enable && row.module == forge_module_cms::MODULE_ID)
    {
        Some(wiring::modules::CmsAssembleSlots {
            store: forge_module_cms::PgContentStore::shared(db.clone()),
            audit: audit.clone(),
            tenant_scoped: config.tenant_mode == TenantMode::Multi,
            member_enabled,
        })
    } else {
        None
    };

    #[cfg(feature = "module-mall")]
    let mall_notifier: Option<Arc<dyn forge_module_mall::MallNotifier>> =
        messaging_slots.as_ref().map(|slots| {
            Arc::new(crate::mall_notifier::HostMallNotifier::new(
                slots.publisher.clone(),
            )) as Arc<dyn forge_module_mall::MallNotifier>
        });

    #[cfg(feature = "module-mall")]
    let mall_slots = if resolved
        .modules
        .iter()
        .any(|row| row.enable && row.module == forge_module_mall::MODULE_ID)
    {
        Some(wiring::modules::MallAssembleSlots {
            store: forge_module_mall::PgCommerceStore::shared(db.clone()),
            mode: if config.mall_single_merchant {
                forge_module_mall::MallMode::Single
            } else {
                forge_module_mall::MallMode::Multi
            },
            default_merchant: config.mall_default_merchant.clone(),
            audit: audit.clone(),
            tenant_scoped: config.tenant_mode == TenantMode::Multi,
            member_enabled,
            refund_gateway: mall_refund_gateway,
            notifier: mall_notifier,
        })
    } else {
        None
    };

    let extra = wiring::modules::ExtraAssembleSlots {
        integration_catalog,
        integrations: integrations_slots,
        #[cfg(feature = "module-payment")]
        payment: payment_slots,
        #[cfg(feature = "member")]
        member: member_slots,
        #[cfg(feature = "module-mall")]
        mall: mall_slots,
        #[cfg(feature = "module-cms")]
        cms: cms_slots,
        settings: Some(forge_module_settings::SettingsServiceSlot(
            settings_service.clone(),
        )),
        #[cfg(feature = "module-distribution")]
        distribution_network,
    };

    // Audit sink is created before Module assemble so AI Admin HTTP can audit writes.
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
            tenant_scoped: tenant_mode == TenantMode::Multi,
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
        let customer_signer = config
            .customer_session_secret
            .as_deref()
            .map(forge_module_assistant::CustomerSessionSigner::new)
            .transpose()?
            .map(Arc::new);
        let slot = forge_module_assistant::AssistantRuntimeSlot::new(
            resolved.assistant.clone(),
            customer_signer,
            tenant_mode == TenantMode::Multi,
        )
        .map_err(|e| format!("assistant runtime slot: {e}"))?;
        if slot.has_customer() && slot.customer_signer().is_none() {
            return Err(
                "FORGE_CUSTOMER_SESSION_SECRET is required when the customer assistant profile is enabled"
                    .to_string(),
            );
        }
        Some(slot)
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
    // Side effects only after capability preflight succeeded. Schema work runs
    // on the audited platform pool: migrations and the RLS installer touch
    // every tenant, so they must not execute under a tenant GUC.
    with_tenant(TenantContext::Global, async {
        let expected = crate::database::enabled_module_fragments(&resolved);
        crate::database::assert_registry_matches(&expected, &modules.migration_fragments)?;
        match config.migration_mode {
            crate::config::MigrationMode::Off => Ok(()),
            crate::config::MigrationMode::Verify => {
                // Read-only pods: refuse to serve against a drifted/pending schema.
                crate::database::assert_removal_guard(&db, &modules.migration_owners).await?;
                crate::database::verify(&db, modules.migration_fragments.clone()).await
            }
            crate::config::MigrationMode::Boot => {
                // One global lock spans host + module migrations.
                let guard = forge_data_postgres::acquire_global_migrate_lock(&db)
                    .await
                    .map_err(|error| error.to_string())?;
                let result = async {
                    crate::database::assert_removal_guard(&db, &modules.migration_owners).await?;
                    crate::database::apply(&db, modules.migration_fragments.clone()).await?;
                    crate::database::rls::verify(&db).await
                }
                .await;
                let _ = guard.release().await;
                result
            }
        }
    })
    .await?;
    if let Some(runtime) = &integrations_runtime {
        // Boot applies deployment-level provider defaults (including settings
        // rows with tenant_id NULL), which tenant pools cannot write.
        with_tenant(TenantContext::Global, runtime.boot_apply_all())
            .await
            .map_err(|error| format!("apply storage/integrations providers: {error}"))?;
    }
    #[cfg(feature = "module-payment")]
    if let Some((store, runtime, loader)) = payment_runtime_bootstrap {
        let tenants = with_tenant(TenantContext::Global, store.list_tenant_ids())
            .await
            .map_err(|error| format!("payment tenant discovery: {error}"))?;
        for tenant_id in tenants {
            let context = TenantId::new(tenant_id.clone())
                .map(TenantContext::Tenant)
                .map_err(|error| format!("payment tenant `{tenant_id}`: {error}"))?;
            with_tenant(context, loader.reload(&runtime, &tenant_id))
                .await
                .map_err(|error| {
                    format!("payment runtime snapshot for tenant `{tenant_id}`: {error}")
                })?;
        }
    }
    #[cfg(feature = "module-ai")]
    if let Some(rt) = &ai_runtime {
        with_tenant(TenantContext::Global, rt.publish_after_migrate()).await?;
    }
    #[cfg(feature = "module-assistant")]
    if let Some(slot) = &assistant_slot {
        let gateway = shared_ai_gateway.clone().ok_or_else(|| {
            "forge.module.assistant requires SharedAiGateway before initialize".to_string()
        })?;
        let invocations = ai_runtime.as_ref().map(|rt| Arc::clone(&rt.invocations));
        slot.initialize(
            &db,
            gateway as Arc<dyn forge_module_ai_api::AiGateway>,
            &modules.capability_catalog,
            audit.clone(),
            invocations,
        )
        .await
        .map_err(|e| format!("assistant runtime initialize: {e}"))?;
    }
    modules
        .registration
        .start()
        .await
        .map_err(|e| format!("start modules: {e}"))?;

    let storage = wiring::storage::build(
        &config,
        &db,
        object_registry.clone(),
        config.storage_upload_signing_key.clone(),
    )
    .await?;
    let mut jobs = wiring::jobs::build(
        &db,
        &role_plan,
        modules.job_handlers,
        users_dyn.clone(),
        &config,
        shared_job_queue.clone(),
        Some((storage.clone(), audit.clone())),
        Some((Arc::new(PgCatalog::new(db.clone())), catalog.clone())),
    )
    .await?;
    // Listener bind (outbox dispatcher) stays after migrate + module start.
    #[cfg(feature = "module-distribution")]
    let commerce_jobs_enabled = resolved
        .modules
        .iter()
        .any(|row| row.enable && row.module == forge_module_mall::MODULE_ID)
        && resolved.modules.iter().any(|row| {
            row.enable && row.module == forge_module_distribution::DISTRIBUTION_MODULE_ID
        });
    #[cfg(not(feature = "module-distribution"))]
    let commerce_jobs_enabled = false;
    let outbox = wiring::outbox::build(
        &db,
        &role_plan,
        config.event_relay_batch,
        &mut jobs.role_runtime,
        shared_job_queue.clone(),
        commerce_jobs_enabled,
    );
    wiring::activation_worker::start(
        &role_plan,
        invites.clone(),
        settings_service.clone(),
        messaging_runtime.templates.clone(),
        config.public_url.clone(),
        &mut jobs.role_runtime,
    );
    #[cfg(feature = "module-assistant")]
    if let Some(slot) = &assistant_slot {
        crate::assistant_host::start(db.clone(), slot.clone(), &mut jobs.role_runtime);
    }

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
    let app_descriptors: Vec<_> = modules
        .module_ids
        .iter()
        .filter_map(|id| crate::catalog::describe(id.as_str()))
        .collect();
    let surfaces = std::mem::take(&mut modules.application_surfaces).surfaces;
    let app_catalog = Arc::new(
        AppCatalog::build(&app_descriptors, &surfaces)
            .map_err(|e| format!("app catalog: {e}"))?,
    );
    let shell_index = Arc::new(
        forge_module_system::AppShellIndex::build(
            app_catalog.as_ref(),
            &app_descriptors,
            &surfaces,
            &modules.shell_packs.packs,
            &modules.admin_route_scopes.scopes,
            &menus,
        )
        .map_err(|e| format!("app shell index: {e}"))?,
    );
    let products_path = std::env::var("FORGE_PRODUCTS_FILE")
        .ok()
        .map(std::path::PathBuf::from);
    let hosted = forge_module_system::HostedFeatures::build(
        &app_descriptors,
        app_catalog.as_ref(),
    )
    .map_err(|e| format!("hosted features: {e}"))?;
    let products = Arc::new(
        forge_module_system::ProductRegistry::load(
            catalog.clone(),
            app_catalog.clone(),
            shell_index.clone(),
            hosted,
            crate::products::load_products(products_path.as_deref())?,
        )
        .await
        .map_err(|e| format!("product catalog: {e}"))?,
    );
    require_product_catalog(products.snapshot().entries(), config.tenant_mode)?;
    let tenant_scope = match config.tenant_mode {
        TenantMode::Single => forge_module_system::TenantScope::Single,
        TenantMode::Multi => forge_module_system::TenantScope::Multi,
    };
    feature_gate.configure(products.clone(), catalog.clone(), tenant_scope);
    let shell_resolver = Arc::new(forge_module_system::ShellResolver::new(
        shell_index.clone(),
        products.clone(),
        catalog.clone(),
        tenant_scope,
        std::time::Duration::from_secs(60),
    ));
    crate::wiring::product_listener::spawn(db.clone(), products.clone(), shell_resolver.clone());
    // Read-only catalog (ADR-030 §4): compiled registry descriptors + profile
    // enablement + menu seed titles. No second module table.
    let app_catalog_view = Arc::new(crate::catalog::app_catalog_view(
        app_catalog.as_ref(),
        &crate::catalog::compiled_descriptors(),
        &crate::catalog::enabled_module_ids(&resolved),
        &menus,
    ));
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
                template_store: messaging_runtime.template_store.clone(),
                email: email_driver.clone(),
                optouts: messaging_runtime.optouts.clone(),
                test_send_limiter: Arc::new(forge_module_messaging::TestSendLimiter::new()),
                test_send_allow: Arc::from(config.messaging_test_send_allow.clone()),
                tenant_scoped: config.tenant_mode == TenantMode::Multi,
            }
        });
    let integration_tenant_scoped = config.tenant_mode == TenantMode::Multi;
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
                    verification_policies: verification_policies.clone(),
                    verification_inbox: verification_inbox.clone(),
                    tenant_scoped: integration_tenant_scoped,
                },
            );
    #[cfg(feature = "member")]
    let (member_public, member_authenticated, member_protected, member_auth) =
        match member_route_parts {
            Some((members, wechat, verification, client_address)) => (
                Some(forge_module_member::MemberPublicState {
                    members: members.clone(),
                    wechat,
                    verification: verification.clone(),
                    client_address: client_address.clone(),
                    tenant_policy: forge_module_member::MemberTenantPolicy {
                        default_tenant: config.member_tenant.clone(),
                        header_name: config.member_tenant_header.clone(),
                        header_required: config.member_tenant_header_required,
                        allowlist: config.member_tenant_allow.clone(),
                    },
                    tenant_gate: Some(wiring::member_drivers::tenant_gate(catalog.clone())),
                }),
                Some(forge_module_member::MemberAuthHttpState {
                    members: members.clone(),
                    verification,
                    client_address,
                }),
                Some(forge_module_member::MemberProtectedState {
                    members: members.clone(),
                    audit: audit.clone(),
                    tenant_scoped: config.tenant_mode == TenantMode::Multi,
                }),
                Some(forge_auth::MemberAuthState {
                    resolver: forge_module_member::MemberModule::resolver(members),
                    tenant_products: Some(wiring::tenant_product::shared(catalog.clone())),
                }),
            ),
            None => (None, None, None, None),
        };
    #[cfg(feature = "member")]
    let messaging_member = if messaging_enabled && member_enabled {
        Some(forge_module_messaging::MessagingMemberState {
            inbox: inbox_store.clone(),
            preferences: messaging_runtime.preferences.clone(),
        })
    } else {
        None
    };
    #[cfg(feature = "mcp-http")]
    let mcp_gateway = crate::http::McpHttpGateway::from_admin(admin.clone(), audit.clone());
    let objects = object_registry.facade();
    #[cfg(feature = "agent-run")]
    let runs_gateway = {
        let handles =
            wiring::ai::build_agent_runs(&db, object_registry.clone(), modules.run_kinds.clone())
                .await?;
        // Retention workers build their own SharedRunStore in wiring/jobs.
        let _ = handles.shared_store;
        handles.gateway
    };
    let mounted = wiring::route_mount::mount_product_routes(
        modules.public_routes,
        modules.public_catalog,
        modules.protected_routes,
        modules.protected_catalog,
        modules.member_routes,
        modules.member_catalog,
        wiring::route_mount::RouteMountInput {
            app_catalog: app_catalog.clone(),
            app_catalog_view: app_catalog_view.clone(),
            scim: std::sync::Arc::new(forge_module_system::PgCatalog::new(db.clone())),
            auth: auth.clone(),
            users: users_dyn.clone(),
            sessions: sessions_dyn,
            hasher: hasher_bind.clone(),
            catalog: catalog.clone(),
            captchas,
            invalidation: invalidation.clone(),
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
            tenant_mode: config.tenant_mode,
            cookie_secure: config.cookie_secure,
            trust_forwarded: config.trust_forwarded,
            saved_views,
            resources: openapi_resources.clone(),
            storage: Some(storage),
            job_admin: Some(jobs.job_admin),
            messaging: messaging_http,
            messaging_public: messaging_enabled.then(|| {
                forge_module_messaging::MessagingPublicState {
                    signer: messaging_runtime.signer.clone(),
                    optouts: messaging_runtime.optouts.clone(),
                }
            }),
            integrations: integrations_http,
            realtime: Some(crate::http::RealtimeState {
                hub: realtime_hub,
                policy: Arc::new(config.ws_origins.clone()),
            }),
            #[cfg(feature = "member")]
            member_public,
            #[cfg(feature = "member")]
            member_authenticated,
            #[cfg(feature = "member")]
            messaging_member,
            #[cfg(feature = "member")]
            member_protected,
            #[cfg(feature = "mcp-http")]
            mcp: Some(crate::http::mcp::McpHttpState {
                gateway: mcp_gateway,
                policy: Arc::new(config.ws_origins.clone()),
            }),
            #[cfg(feature = "agent-run")]
            runs: Some(runs_gateway),
            admin_route_scopes: modules.admin_route_scopes.scopes.clone(),
            shell_index: shell_index.clone(),
            shell_resolver: shell_resolver.clone(),
            products: products.clone(),
            invites: invites.clone(),
        },
    )?;

    let effective_permissions = wiring::effective_auth::shared(catalog.clone(), products.clone());
    let http = wiring::http::assemble(wiring::http::AssembleHttpInput {
        config: &config,
        db: &db,
        auth,
        effective_permissions,
        public_routes: mounted.public,
        public_catalog: mounted.public_catalog,
        protected_routes: mounted.protected,
        protected_catalog: mounted.protected_catalog,
        member_routes: mounted.member,
        member_catalog: mounted.member_catalog,
        #[cfg(feature = "member")]
        member_auth,
        #[cfg(not(feature = "member"))]
        member_auth: None,
        tenant_products: Some(wiring::tenant_product::shared(catalog.clone())),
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
        // Seeds provision blueprints, tenants, memberships and deployment
        // defaults across every tenant; run them on the platform pool.
        with_tenant(
            TenantContext::Global,
            wiring::seeds::run(wiring::seeds::SeedRunInput {
                db: &db,
                admin_password,
                seed_force,
                seed_samples,
                catalog: catalog.clone(),
                users: users_dyn.clone(),
                hasher: hasher_bind,
                invalidation: invalidation.clone(),
                inbox: seed_inbox,
                menus,
                active_owner_ids,
                bootstrap: config.bootstrap.clone(),
            }),
        )
        .await?;
    }

    // Boot product bootstrap, after the seeds and on the platform pool: single
    // mode keeps `default` assigned to the whole catalog, and every catalog
    // product derives its system roles (deployment always, tenant for each
    // tenant assigned to it). Both steps are idempotent — an unchanged boot
    // writes nothing, so a restart is a no-op. The catalog gate above already
    // refused an empty catalog, so there is always something to derive.
    let boot_products = products.snapshot();
    let system_roles = with_tenant(
        TenantContext::Global,
        wiring::product_bootstrap::run(wiring::product_bootstrap::ProductBootstrapInput {
            tenant_mode: config.tenant_mode,
            catalog: catalog.as_ref(),
            users: users_dyn.as_ref(),
            invalidation: invalidation.as_ref(),
            apps: app_catalog.as_ref(),
            hosted: products.hosted(),
            products: boot_products.as_ref(),
        }),
    )
    .await?;
    tracing::info!(
        tenant_mode = ?config.tenant_mode,
        system_roles,
        "boot product bootstrap"
    );

    Ok(BuiltHost {
        router: http.router,
        admin,
        runtime_roles: jobs.role_runtime,
        module_app,
    })
}

#[cfg(test)]
mod tests {
    use super::require_product_catalog;
    use crate::config::TenantMode;

    #[test]
    fn empty_product_catalog_fails_closed_in_both_tenant_modes() {
        for mode in [TenantMode::Single, TenantMode::Multi] {
            let err = require_product_catalog(&[], mode).unwrap_err();
            assert!(err.contains("product catalog is empty"), "{err}");
        }
    }

    #[test]
    fn one_product_satisfies_boot_validation() {
        let products = vec![forge_module_system::Product {
            id: "commerce.suite".into(),
            title: "Commerce".into(),
            apps: vec!["forge.app.mall".into()],
            ..Default::default()
        }];
        for mode in [TenantMode::Single, TenantMode::Multi] {
            require_product_catalog(&products, mode).unwrap();
        }
    }
}
