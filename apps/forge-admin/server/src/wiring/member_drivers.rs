//! C-end member adapters shared by messaging, payment and member routes
//! (feature `member`).

use crate::wiring;
use forge_module_integrations::ConnectionStore;
use forge_module_integrations_api::{IntegrationApplicationType, IntegrationCatalog, ProviderKey};
use forge_module_member::{Member, MemberStore, SharedMembers, WeChatLogin};
use forge_module_messaging_api::{ApiError, MsgFuture, RecipientContact, RecipientDirectory};
use forge_module_payment_api::{
    PaymentError, PaymentFuture, PaymentPayerLink, PaymentPrincipal, PaymentScene,
};
use forge_module_system::SharedCatalog;
use std::sync::Arc;

/// Member directory for C-end messaging. `test_only` members never expose
/// addresses and never receive production broadcasts.
struct MemberDirectory {
    members: SharedMembers,
}

impl MemberDirectory {
    fn usable(member: &Member) -> bool {
        member.status == "active" && !member.test_only
    }
}

impl RecipientDirectory for MemberDirectory {
    fn lookup<'a>(&'a self, user_id: &'a str) -> MsgFuture<'a, Option<RecipientContact>> {
        Box::pin(async move {
            let Some(member) = self
                .members
                .get(user_id)
                .await
                .map_err(ApiError::Internal)?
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
            Ok(Some(RecipientContact { email, phone }))
        })
    }
}

pub fn directory(members: SharedMembers) -> Arc<dyn RecipientDirectory> {
    Arc::new(MemberDirectory { members })
}

/// Resolves a member's linked provider identity for JSAPI / Mini Program pay.
struct HostPayerLink {
    store: Arc<dyn MemberStore>,
}

impl PaymentPayerLink for HostPayerLink {
    fn provider_subject<'a>(
        &'a self,
        principal: &'a PaymentPrincipal,
        provider: &'a ProviderKey,
        scene: PaymentScene,
    ) -> PaymentFuture<'a, Option<String>> {
        Box::pin(async move {
            let provider_key = if provider != &ProviderKey::wechat() {
                return Ok(None);
            } else {
                match scene {
                    PaymentScene::WechatJsapi => "wechat_oa",
                    PaymentScene::WechatMiniProgram => "wechat_mnp",
                    _ => return Ok(None),
                }
            };
            self.store
                .find_social_by_member(&principal.payer_id, provider_key)
                .await
                .map_err(PaymentError::Internal)
        })
    }
}

pub fn payer_link(store: Arc<dyn MemberStore>) -> Arc<dyn PaymentPayerLink> {
    Arc::new(HostPayerLink { store })
}

struct HostMemberTenantGate {
    catalog: SharedCatalog,
}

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

pub fn tenant_gate(catalog: SharedCatalog) -> Arc<dyn forge_module_member::MemberTenantGate> {
    Arc::new(HostMemberTenantGate { catalog })
}

struct HostWeChatLogin {
    vault: Option<Arc<dyn ConnectionStore>>,
    catalog: Option<Arc<dyn IntegrationCatalog>>,
}

pub fn wechat_login(
    vault: Option<Arc<dyn ConnectionStore>>,
    catalog: Option<Arc<dyn IntegrationCatalog>>,
) -> Arc<dyn WeChatLogin> {
    Arc::new(HostWeChatLogin { vault, catalog })
}

#[async_trait::async_trait]
impl WeChatLogin for HostWeChatLogin {
    async fn mnp_login(
        &self,
        application_id: &str,
        code: &str,
    ) -> Result<(String, Option<String>), String> {
        let resolved = self
            .resolve_application(application_id, "app_secret")
            .await?;
        if resolved.application.app_type != IntegrationApplicationType::WechatMiniProgram {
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
        if resolved.application.app_type != IntegrationApplicationType::WechatOfficialAccount {
            return Err(format!(
                "application `{application_id}` is not a WeChat Official Account"
            ));
        }
        wiring::providers::wechat_oa_oauth(&resolved.application.app_id, &resolved.secret, code)
            .await
    }
}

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
        // Member login resolves a tenant/product-scoped application secret, so
        // the scope is stated explicitly; a missing tenant is an error, never a
        // cross-tenant lookup.
        let scope = match forge_kernel::core::current_tenant_product() {
            Some(scope) => forge_module_integrations::ConnectionScope::for_scope_columns(
                Some(scope.tenant_id.as_str()),
                Some(scope.tenant_product_id.as_str()),
            ),
            None => match forge_kernel::core::current_tenant_id() {
                Some(tenant) => forge_module_integrations::ConnectionScope::for_scope_columns(
                    Some(tenant.as_str()),
                    None,
                ),
                None => Err("tenant context is required to resolve an integration secret".into()),
            },
        }?;
        let resolved = forge_module_integrations::resolve_application_secret(
            catalog, store, &scope, &id, field,
        )
        .await
        .map_err(|error| error.to_string())?;
        if resolved.application.provider != ProviderKey::wechat() {
            return Err(format!(
                "application `{application_id}` is not a WeChat application"
            ));
        }
        Ok(resolved)
    }
}
