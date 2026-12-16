//! Testable host assembly — orchestrates wiring slices without binding TCP.

use crate::config::{validate_secret, AppConfig, TenantMode};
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
    AppAccessPolicy, AppCatalog, CaptchaSettings, CaptchaStore, PgCaptchaStore, PgCatalog,
    PgSavedViewStore, RedisCaptchaStore, SharedAppAccessPolicy, SharedCatalog, SharedHasher,
    SharedSavedViews, SharedSessions, SharedUsers,
};
use forge_module_system_api::LoginMfaDeps;
use forge_storage::ObjectStoreRegistry;
use std::sync::Arc;

type AppAdmin = Arc<AdminRuntime<PermissionPolicy>>;

/// Host adapter over the single settings surface for `ui.multi_app.enabled`.
#[derive(Clone)]
struct HostAppPolicy(Arc<forge_module_settings::SettingsService>);

impl AppAccessPolicy for HostAppPolicy {
    fn multi_app_enabled<'a>(
        &'a self,
        tenant: Option<&'a str>,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<bool, String>> + Send + 'a>>
    {
        Box::pin(async move {
            let tenant = tenant
                .map(forge_kernel::core::TenantId::new)
                .transpose()
                .map_err(|e| e.to_string())?;
            self.0
                .bool("ui.multi_app.enabled", tenant.as_ref())
                .await
                .map_err(|e| e.to_string())
        })
    }
}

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
    let verification_pepper =
        resolve_verification_pepper(config.verification_pepper.as_deref(), loopback)?;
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

    let platform_secrets = forge_module_integrations::empty_platform_secrets();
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
        let pepper = resolve_integrations_pepper(config.integrations_pepper.as_deref(), loopback)?;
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
                    Arc::new(MemberDirectory { members: store }),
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
        let payer_link: Arc<dyn forge_module_payment_api::PaymentPayerLink> =
            Arc::new(HostPayerLink {
                store: store.clone(),
            });
        let wechat: Arc<dyn forge_module_member::WeChatLogin> = Arc::new(HostWeChatLogin {
            vault: vault_for_wechat.clone(),
            catalog: integration_catalog.clone(),
        });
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
                provider_factories.push(Arc::new(HostWechatPaymentFactory {
                    vault,
                    public_url: config.public_url.clone(),
                }));
            }
            #[cfg(feature = "payment-alipay")]
            {
                let vault = vault_for_wechat
                    .clone()
                    .ok_or("payment-alipay requires the integrations secret vault")?;
                provider_factories.push(Arc::new(HostAlipayPaymentFactory {
                    vault,
                    public_url: config.public_url.clone(),
                }));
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
            Arc::new(HostPaymentConfigChange {
                store: slots.runtime.store.clone(),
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
    if config.tenant_mode == TenantMode::Multi && products.snapshot().entries().is_empty() {
        return Err("product catalog is empty in multi-tenant mode".into());
    }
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
    let app_policy: SharedAppAccessPolicy = Arc::new(HostAppPolicy(settings_service.clone()));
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
                    tenant_gate: Some(Arc::new(HostMemberTenantGate {
                        catalog: catalog.clone(),
                    })),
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
            app_policy: app_policy.clone(),
            app_catalog_view: app_catalog_view.clone(),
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
        },
    )?;

    let http = wiring::http::assemble(wiring::http::AssembleHttpInput {
        config: &config,
        db: &db,
        auth,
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
                catalog,
                users: users_dyn,
                hasher: hasher_bind,
                invalidation: invalidation.clone(),
                inbox: seed_inbox,
                menus,
                active_owner_ids,
            }),
        )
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
        if !loopback {
            validate_secret(raw, "FORGE_INTEGRATIONS_PEPPER", 32)?;
        } else if raw.is_empty() {
            return Err("FORGE_INTEGRATIONS_PEPPER is empty".into());
        }
        return Ok(raw.as_bytes().to_vec());
    }
    if loopback {
        tracing::warn!(
            "FORGE_INTEGRATIONS_PEPPER unset; using ephemeral loopback pepper (dev only)"
        );
        return Ok(b"forge-dev-FORGE_INTEGRATIONS_PEPPER-pepper".to_vec());
    }
    Err("FORGE_INTEGRATIONS_PEPPER is required for non-loopback binds".into())
}

fn resolve_verification_pepper(
    configured: Option<&str>,
    loopback: bool,
) -> Result<Vec<u8>, String> {
    if let Some(raw) = configured {
        if !loopback {
            validate_secret(raw, "FORGE_VERIFICATION_PEPPER", 32)?;
        } else if raw.is_empty() {
            return Err("FORGE_VERIFICATION_PEPPER is empty".into());
        }
        return Ok(raw.as_bytes().to_vec());
    }
    if loopback {
        tracing::warn!(
            "FORGE_VERIFICATION_PEPPER unset; using ephemeral loopback pepper (dev only)"
        );
        return Ok(b"forge-dev-FORGE_VERIFICATION_PEPPER-pepper".to_vec());
    }
    Err("FORGE_VERIFICATION_PEPPER is required for non-loopback binds".into())
}

#[cfg(feature = "module-payment")]
struct HostPaymentConfigChange {
    store: Arc<dyn forge_module_payment::PaymentStore>,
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
                let mut tenants: std::collections::BTreeSet<_> =
                    self.runtime.tenants().await.into_iter().collect();
                tenants.extend(
                    self.store
                        .list_tenant_ids()
                        .await
                        .map_err(|error| format!("payment tenant discovery: {error}"))?,
                );
                for tenant_id in tenants {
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

#[cfg(feature = "payment-wechat")]
struct HostWechatPaymentFactory {
    vault: Arc<dyn forge_module_integrations::ConnectionStore>,
    public_url: Option<String>,
}

#[cfg(feature = "payment-wechat")]
#[async_trait::async_trait]
impl forge_module_payment_api::PaymentProviderFactory for HostWechatPaymentFactory {
    fn provider(&self) -> forge_module_integrations_api::ProviderKey {
        forge_module_integrations_api::ProviderKey::wechat()
    }

    fn build<'a>(
        &'a self,
        context: &'a forge_module_payment_api::NotificationContext,
        scenes: &'a [forge_module_payment_api::PaymentScene],
    ) -> forge_module_payment_api::PaymentFuture<'a, forge_module_payment_api::PaymentProviderRuntime>
    {
        Box::pin(async move {
            for scene in scenes {
                if !matches!(
                    scene,
                    forge_module_payment_api::PaymentScene::WechatNative
                        | forge_module_payment_api::PaymentScene::WechatJsapi
                        | forge_module_payment_api::PaymentScene::WechatMiniProgram
                        | forge_module_payment_api::PaymentScene::WechatApp
                        | forge_module_payment_api::PaymentScene::WechatH5
                ) {
                    return Err(forge_module_payment_api::PaymentError::UnsupportedScene(
                        scene.as_str().into(),
                    ));
                }
            }
            let public_url = self.public_url.as_deref().ok_or_else(|| {
                forge_module_payment_api::PaymentError::PaymentConfigInvalid(
                    "FORGE_PUBLIC_URL is required for WeChat callbacks".into(),
                )
            })?;
            let private_key =
                payment_secret(&self.vault, &context.merchant.connection_id, "private_key")
                    .await?
                    .into_bytes();
            let cert_serial =
                payment_secret(&self.vault, &context.merchant.connection_id, "cert_serial").await?;
            let api_v3_key =
                payment_secret(&self.vault, &context.merchant.connection_id, "api_v3_key").await?;
            let mut platform_certificates = Vec::new();
            let mut platform_public_keys = Vec::new();
            for key in &context.trust_keys {
                if key.provider != context.provider
                    || !key.is_active_at(payment_now_unix())
                    || !wechat_key_matches(key, context)
                {
                    continue;
                }
                let (connection_id, field) = payment_secret_ref(&key.secret_ref)?;
                let raw = payment_secret(&self.vault, connection_id, field).await?;
                let material = decode_trust_material(raw);
                if field.contains("certificate") || field.contains("cert") {
                    platform_certificates.push(material);
                } else {
                    platform_public_keys.push((key.key_id.clone(), material));
                }
            }
            if platform_certificates.is_empty() && platform_public_keys.is_empty() {
                return Err(
                    forge_module_payment_api::PaymentError::PaymentConfigInvalid(
                        "WeChat payment requires a provider trust certificate or public key".into(),
                    ),
                );
            }
            let notify_url = format!(
                "{}/webhooks/payment/wechat/{}",
                public_url.trim_end_matches('/'),
                context.binding_public_id
            );
            let refund_notify_url = format!("{notify_url}/refund");
            let credentials = forge_payment_wechat::WechatCredentials {
                app_id: context.application.app_id.clone(),
                merchant_id: context.merchant.merchant_id.clone(),
                api_v3_key,
                private_key_pem: private_key,
                cert_serial,
                notify_url,
                refund_notify_url,
                platform_certificates,
                platform_public_keys,
            };
            let client =
                forge_payment_wechat::WechatNativeAdapter::build_client(&credentials).await?;
            let requested: std::collections::BTreeSet<_> = if scenes.is_empty() {
                [forge_module_payment_api::PaymentScene::WechatNative]
                    .into_iter()
                    .collect()
            } else {
                scenes.iter().copied().collect()
            };
            let mut adapters = Vec::new();
            let mut verifier = None;
            let mut refund_verifier = None;
            for scene in requested {
                let adapter = Arc::new(
                    forge_payment_wechat::WechatNativeAdapter::from_client_for_scene(
                        client.clone(),
                        credentials.notify_url.clone(),
                        credentials.refund_notify_url.clone(),
                        scene,
                    ),
                );
                if verifier.is_none() {
                    verifier = Some(adapter.clone()
                        as Arc<dyn forge_module_payment_api::PaymentNotificationVerifier>);
                    refund_verifier = Some(adapter.clone()
                        as Arc<dyn forge_module_payment_api::PaymentRefundNotificationVerifier>);
                }
                adapters.push(adapter as Arc<dyn forge_module_payment_api::PaymentAdapter>);
            }
            let verifier: Arc<dyn forge_module_payment_api::PaymentNotificationVerifier> =
                verifier.expect("at least one WeChat adapter");
            Ok(forge_module_payment_api::PaymentProviderRuntime {
                adapters,
                verifier,
                refund_verifier,
            })
        })
    }
}

#[cfg(any(feature = "payment-wechat", feature = "payment-alipay"))]
fn payment_now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

#[cfg(any(feature = "payment-wechat", feature = "payment-alipay"))]
async fn payment_secret(
    vault: &Arc<dyn forge_module_integrations::ConnectionStore>,
    connection_id: &str,
    field: &str,
) -> Result<String, forge_module_payment_api::PaymentError> {
    vault
        .secret_by_connection(connection_id, field)
        .await
        .map_err(|_| {
            forge_module_payment_api::PaymentError::PaymentConfigInvalid(format!(
                "unable to read payment secret field `{field}`"
            ))
        })?
        .filter(|value| !value.is_empty())
        .ok_or_else(|| {
            forge_module_payment_api::PaymentError::PaymentConfigInvalid(format!(
                "payment secret field `{field}` is not configured"
            ))
        })
}

#[cfg(any(feature = "payment-wechat", feature = "payment-alipay"))]
fn payment_secret_ref(
    secret_ref: &str,
) -> Result<(&str, &str), forge_module_payment_api::PaymentError> {
    let (connection_id, field) = secret_ref.split_once(':').ok_or_else(|| {
        forge_module_payment_api::PaymentError::PaymentConfigInvalid(
            "trust key secret_ref must use connection_id:field".into(),
        )
    })?;
    if connection_id.is_empty() || field.is_empty() {
        return Err(
            forge_module_payment_api::PaymentError::PaymentConfigInvalid(
                "trust key secret_ref must use connection_id:field".into(),
            ),
        );
    }
    Ok((connection_id, field))
}

#[cfg(feature = "payment-wechat")]
fn decode_trust_material(raw: String) -> Vec<u8> {
    use base64::Engine;
    if raw.contains("-----BEGIN ") {
        return raw.into_bytes();
    }
    base64::engine::general_purpose::STANDARD
        .decode(raw.as_bytes())
        .unwrap_or_else(|_| raw.into_bytes())
}

#[cfg(feature = "payment-wechat")]
fn wechat_key_matches(
    key: &forge_module_integrations_api::ProviderTrustKey,
    context: &forge_module_payment_api::NotificationContext,
) -> bool {
    match key.scope {
        forge_module_integrations_api::TrustKeyScope::Provider => true,
        forge_module_integrations_api::TrustKeyScope::Application => {
            key.scope_id.as_deref() == Some(context.application.id.as_str())
        }
        forge_module_integrations_api::TrustKeyScope::Merchant => {
            key.scope_id.as_deref() == Some(context.merchant.id.as_str())
        }
    }
}

#[cfg(feature = "payment-alipay")]
struct HostAlipayPaymentFactory {
    vault: Arc<dyn forge_module_integrations::ConnectionStore>,
    public_url: Option<String>,
}

#[cfg(feature = "payment-alipay")]
#[async_trait::async_trait]
impl forge_module_payment_api::PaymentProviderFactory for HostAlipayPaymentFactory {
    fn provider(&self) -> forge_module_integrations_api::ProviderKey {
        forge_module_integrations_api::ProviderKey::alipay()
    }

    fn build<'a>(
        &'a self,
        context: &'a forge_module_payment_api::NotificationContext,
        scenes: &'a [forge_module_payment_api::PaymentScene],
    ) -> forge_module_payment_api::PaymentFuture<'a, forge_module_payment_api::PaymentProviderRuntime>
    {
        Box::pin(async move {
            for scene in scenes {
                if !matches!(
                    scene,
                    forge_module_payment_api::PaymentScene::AlipayPage
                        | forge_module_payment_api::PaymentScene::AlipayWap
                        | forge_module_payment_api::PaymentScene::AlipayApp
                        | forge_module_payment_api::PaymentScene::AlipayMiniProgram
                ) {
                    return Err(forge_module_payment_api::PaymentError::UnsupportedScene(
                        scene.as_str().into(),
                    ));
                }
            }
            let public_url = self.public_url.as_deref().ok_or_else(|| {
                forge_module_payment_api::PaymentError::PaymentConfigInvalid(
                    "FORGE_PUBLIC_URL is required for Alipay callbacks".into(),
                )
            })?;
            let private_key =
                payment_secret(&self.vault, &context.merchant.connection_id, "private_key").await?;
            let app_cert_sn = optional_payment_secret(
                &self.vault,
                &context.merchant.connection_id,
                "app_cert_sn",
            )
            .await?;
            let root_cert_sn = optional_payment_secret(
                &self.vault,
                &context.merchant.connection_id,
                "root_cert_sn",
            )
            .await?;
            let sandbox = optional_payment_secret(
                &self.vault,
                &context.merchant.connection_id,
                "alipay_sandbox",
            )
            .await?
            .as_deref()
            .is_some_and(|value| {
                matches!(
                    value.trim().to_ascii_lowercase().as_str(),
                    "1" | "true" | "yes"
                )
            });
            let gateway_url = optional_payment_secret(
                &self.vault,
                &context.merchant.connection_id,
                "alipay_gateway_url",
            )
            .await?
            .unwrap_or_default();
            let mut alipay_public_keys = Vec::new();
            for key in &context.trust_keys {
                if key.provider != context.provider
                    || !key.is_active_at(payment_now_unix())
                    || !alipay_key_matches(key, context)
                {
                    continue;
                }
                let (connection_id, field) = payment_secret_ref(&key.secret_ref)?;
                alipay_public_keys.push(payment_secret(&self.vault, connection_id, field).await?);
            }
            if alipay_public_keys.is_empty() {
                return Err(
                    forge_module_payment_api::PaymentError::PaymentConfigInvalid(
                        "Alipay requires a trusted Alipay public key".into(),
                    ),
                );
            }
            let credentials = forge_payment_alipay::AlipayCredentials {
                app_id: context.application.app_id.clone(),
                merchant_id: context.merchant.merchant_id.clone(),
                private_key,
                alipay_public_keys,
                app_cert_sn,
                root_cert_sn,
                gateway_url,
                notify_url: format!(
                    "{}/webhooks/payment/alipay/{}",
                    public_url.trim_end_matches('/'),
                    context.binding_public_id
                ),
                sandbox,
            };
            let transport: Arc<dyn forge_payment_alipay::AlipayTransport> = Arc::new(
                forge_payment_alipay::ReqwestAlipayTransport::new()
                    .map_err(forge_module_payment_api::PaymentError::Internal)?,
            );
            let requested: std::collections::BTreeSet<_> = if scenes.is_empty() {
                [forge_module_payment_api::PaymentScene::AlipayPage]
                    .into_iter()
                    .collect()
            } else {
                scenes.iter().copied().collect()
            };
            let mut adapters = Vec::new();
            let mut verifier = None;
            for scene in requested {
                let adapter = Arc::new(forge_payment_alipay::AlipayAdapter::from_credentials(
                    credentials.clone(),
                    transport.clone(),
                    scene,
                )?);
                if verifier.is_none() {
                    verifier = Some(adapter.clone()
                        as Arc<dyn forge_module_payment_api::PaymentNotificationVerifier>);
                }
                adapters.push(adapter as Arc<dyn forge_module_payment_api::PaymentAdapter>);
            }
            Ok(forge_module_payment_api::PaymentProviderRuntime {
                adapters,
                verifier: verifier.expect("at least one Alipay adapter"),
                refund_verifier: None,
            })
        })
    }
}

#[cfg(feature = "payment-alipay")]
fn alipay_key_matches(
    key: &forge_module_integrations_api::ProviderTrustKey,
    context: &forge_module_payment_api::NotificationContext,
) -> bool {
    match key.scope {
        forge_module_integrations_api::TrustKeyScope::Provider => true,
        forge_module_integrations_api::TrustKeyScope::Application => {
            key.scope_id.as_deref() == Some(context.application.id.as_str())
        }
        forge_module_integrations_api::TrustKeyScope::Merchant => {
            key.scope_id.as_deref() == Some(context.merchant.id.as_str())
        }
    }
}

#[cfg(any(feature = "payment-wechat", feature = "payment-alipay"))]
async fn optional_payment_secret(
    vault: &Arc<dyn forge_module_integrations::ConnectionStore>,
    connection_id: &str,
    field: &str,
) -> Result<Option<String>, forge_module_payment_api::PaymentError> {
    vault
        .secret_by_connection(connection_id, field)
        .await
        .map_err(|_| {
            forge_module_payment_api::PaymentError::PaymentConfigInvalid(format!(
                "unable to read payment secret field `{field}`"
            ))
        })
}

/// Member directory for C-end messaging. `test_only` members never expose
/// addresses and never receive production broadcasts.
#[cfg(feature = "member")]
struct MemberDirectory {
    members: forge_module_member::SharedMembers,
}

#[cfg(feature = "member")]
impl MemberDirectory {
    fn usable(member: &forge_module_member::Member) -> bool {
        member.status == "active" && !member.test_only
    }
}

#[cfg(feature = "member")]
impl forge_module_messaging_api::RecipientDirectory for MemberDirectory {
    fn lookup<'a>(
        &'a self,
        user_id: &'a str,
    ) -> forge_module_messaging_api::MsgFuture<
        'a,
        Option<forge_module_messaging_api::RecipientContact>,
    > {
        Box::pin(async move {
            let Some(member) = self
                .members
                .get(user_id)
                .await
                .map_err(forge_module_messaging_api::ApiError::Internal)?
            else {
                return Ok(None);
            };
            if !Self::usable(&member) {
                return Ok(None);
            }
            let email = member
                .email
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            let phone = member
                .mobile
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            if email.is_none() && phone.is_none() {
                return Ok(None);
            }
            Ok(Some(forge_module_messaging_api::RecipientContact {
                email,
                phone,
            }))
        })
    }
}

/// Resolves a member's linked provider identity for JSAPI / Mini Program pay.
#[cfg(feature = "member")]
struct HostPayerLink {
    store: Arc<dyn forge_module_member::MemberStore>,
}

#[cfg(feature = "member")]
struct HostMemberTenantGate {
    catalog: SharedCatalog,
}

#[cfg(feature = "member")]
#[async_trait::async_trait]
impl forge_module_member::MemberTenantGate for HostMemberTenantGate {
    async fn tenant_enabled(&self, tenant: &str) -> Result<bool, String> {
        let record = self
            .catalog
            .get_tenant(tenant.to_string())
            .await
            .map_err(|error| error.to_string())?;
        match record {
            Some(row) => Ok(row.status.as_str() == "active"),
            None => Ok(tenant == forge_kernel::core::SINGLE_TENANT_ID),
        }
    }
}

#[cfg(feature = "member")]
impl forge_module_payment_api::PaymentPayerLink for HostPayerLink {
    fn provider_subject<'a>(
        &'a self,
        principal: &'a forge_module_payment_api::PaymentPrincipal,
        provider: &'a forge_module_integrations_api::ProviderKey,
        scene: forge_module_payment_api::PaymentScene,
    ) -> forge_module_payment_api::PaymentFuture<'a, Option<String>> {
        Box::pin(async move {
            let provider_key = if provider != &forge_module_integrations_api::ProviderKey::wechat()
            {
                return Ok(None);
            } else {
                match scene {
                    forge_module_payment_api::PaymentScene::WechatJsapi => "wechat_oa",
                    forge_module_payment_api::PaymentScene::WechatMiniProgram => "wechat_mnp",
                    _ => return Ok(None),
                }
            };
            self.store
                .find_social_by_member(&principal.payer_id, provider_key)
                .await
                .map_err(forge_module_payment_api::PaymentError::Internal)
        })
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
