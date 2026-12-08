//! Member (C-end) module: identity store + `/member/auth/*` public API.

mod auth;
mod schema;
mod store;

#[cfg(feature = "postgres")]
mod pg_store;

pub use auth::assert_member_active;
pub use schema::{MEMBERS_V2_SQL, MEMBERS_V3_SQL, SCHEMA_SQL};
pub use store::{
    oauth_dry_run, sms_dry_run, Member, MemberStore, MemoryMemberStore, SharedMembers,
    SharedSmsCodes, SharedSmsLimiter, SmsCodeRepository, SmsCodeStore, SmsCodesSlot,
    SmsSendLimiter, WeChatLogin, WeChatLoginSlot,
};

#[cfg(feature = "postgres")]
pub use pg_store::{PgMemberStore, PgSmsCodeStore};

use forge_admin_runtime::{
    i18n_map, MenuContribution, MenuSeed, MigrationContribution, MigrationFragment,
    PermissionContribution,
};
use forge_assembly::{ContributedModule, ModuleContributions};
use forge_kernel::module::{
    Module, ModuleBuildContext, ModuleDescriptor, ModuleError, ModuleInitContext, ModuleResult,
    ModuleShutdownContext,
};
use forge_module_messaging_api::SmsTransport;
use forge_web::{PublicRouterContribution, RouterContribution};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

pub const MODULE_ID: &str = "forge.module.member";

pub struct MemberStoreSlot(pub Arc<dyn MemberStore>);

/// Host-injected SMS transport for login codes.
pub struct MemberSmsSlot(pub Arc<dyn SmsTransport>);

pub type SharedMemberSms = Arc<dyn SmsTransport>;

fn migration_fragments() -> Vec<MigrationFragment> {
    vec![
        MigrationFragment::new(1, "member-identity", SCHEMA_SQL),
        MigrationFragment::new(2, "member-last-login", MEMBERS_V2_SQL),
        MigrationFragment::new(3, "member-sms-codes", MEMBERS_V3_SQL),
    ]
}

fn permission_codes() -> Vec<&'static str> {
    vec!["member.read", "member.update"]
}

fn menu_seeds() -> Vec<MenuSeed> {
    vec![
        MenuSeed {
            id: "member".into(),
            parent_id: Some("business".into()),
            title: "会员".into(),
            title_i18n: i18n_map("会员", "Members"),
            path: None,
            component_key: None,
            permission: Some("member.read".into()),
            menu_type: "dir".into(),
            sort: 20,
            owner_id: MODULE_ID.into(),
        },
        MenuSeed {
            id: "member.users".into(),
            parent_id: Some("member".into()),
            title: "会员用户".into(),
            title_i18n: i18n_map("会员用户", "Member users"),
            path: Some("/member/users".into()),
            component_key: Some("member.users".into()),
            permission: Some("member.read".into()),
            menu_type: "menu".into(),
            sort: 1,
            owner_id: MODULE_ID.into(),
        },
    ]
}

pub struct MemberModule {
    store: Arc<dyn MemberStore>,
    wechat: Arc<dyn WeChatLogin>,
    sms: Arc<dyn SmsTransport>,
    sms_codes: SharedSmsCodes,
}

impl MemberModule {
    pub fn catalog_descriptor() -> ModuleDescriptor {
        ModuleDescriptor::new(MODULE_ID)
            .try_version(env!("CARGO_PKG_VERSION"))
            .expect("CARGO_PKG_VERSION must be valid semver")
            .provides("member.auth")
            .requires("integrations.vault")
    }

    pub fn new(
        store: Arc<dyn MemberStore>,
        wechat: Arc<dyn WeChatLogin>,
        sms: Arc<dyn SmsTransport>,
        sms_codes: SharedSmsCodes,
    ) -> Self {
        Self {
            store,
            wechat,
            sms,
            sms_codes,
        }
    }
}

pub fn build(ctx: &ModuleBuildContext) -> ModuleResult<Arc<dyn ContributedModule>> {
    let slot = ctx.require::<MemberStoreSlot>()?;
    let wechat = ctx
        .require::<WeChatLoginSlot>()
        .map(|s| s.0.clone())
        .unwrap_or_else(|_| Arc::new(store::DevWeChatLogin) as Arc<dyn WeChatLogin>);
    let sms = ctx
        .require::<MemberSmsSlot>()
        .map(|s| s.0.clone())
        .unwrap_or_else(|_| Arc::new(store::LogMemberSms) as Arc<dyn SmsTransport>);
    let sms_codes = ctx
        .require::<SmsCodesSlot>()
        .map(|s| s.0.clone())
        .unwrap_or_else(|_| Arc::new(SmsCodeStore::new()) as SharedSmsCodes);
    Ok(Arc::new(MemberModule::new(
        slot.0.clone(),
        wechat,
        sms,
        sms_codes,
    )))
}

impl Module for MemberModule {
    fn descriptor(&self) -> ModuleDescriptor {
        Self::catalog_descriptor()
    }

    fn initialize<'a>(
        &'a self,
        _ctx: &'a ModuleInitContext,
    ) -> Pin<Box<dyn Future<Output = ModuleResult<()>> + Send + 'a>> {
        Box::pin(async { Ok(()) })
    }

    fn shutdown<'a>(
        &'a self,
        _ctx: &'a ModuleShutdownContext,
    ) -> Pin<Box<dyn Future<Output = ModuleResult<()>> + Send + 'a>> {
        Box::pin(async { Ok(()) })
    }
}

impl ContributedModule for MemberModule {
    fn contribute(&self) -> ModuleResult<ModuleContributions> {
        let mut contributions = ModuleContributions::default();
        contributions.migrations =
            MigrationContribution::from_fragments(MODULE_ID, migration_fragments());
        contributions.menus = MenuContribution::from_seeds(menu_seeds());
        contributions.permissions = PermissionContribution::from_codes(permission_codes());
        contributions.public_routes = PublicRouterContribution::from_router(auth::public_routes());
        contributions.protected_routes = RouterContribution::from_router(auth::protected_routes());
        Ok(contributions)
    }

    fn bind_services(&self, services: &mut forge_kernel::di::ContainerBuilder) -> ModuleResult<()> {
        let store = self.store.clone();
        services
            .singleton::<SharedMembers>(move || Ok(store.clone()))
            .map_err(|e| ModuleError::Message(e.to_string()))?;
        let wechat = self.wechat.clone();
        services
            .singleton::<store::SharedWeChatLogin>(move || Ok(wechat.clone()))
            .map_err(|e| ModuleError::Message(e.to_string()))?;
        let sms = self.sms.clone();
        services
            .singleton::<SharedMemberSms>(move || Ok(sms.clone()))
            .map_err(|e| ModuleError::Message(e.to_string()))?;
        let sms_codes = self.sms_codes.clone();
        services
            .singleton::<SharedSmsCodes>(move || Ok(sms_codes.clone()))
            .map_err(|e| ModuleError::Message(e.to_string()))?;
        services
            .singleton::<SharedSmsLimiter>(|| Ok(Arc::new(SmsSendLimiter::default())))
            .map_err(|e| ModuleError::Message(e.to_string()))?;
        Ok(())
    }
}
