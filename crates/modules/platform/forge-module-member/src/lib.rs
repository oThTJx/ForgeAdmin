//! Member (C-end) module: identity store + `/member/auth/*` public API.

mod auth;
mod store;
pub mod verification;
pub mod verification_service;

#[cfg(feature = "postgres")]
mod pg_store;

pub use auth::{
    assert_member_active, authenticated_routes as member_authenticated_routes,
    protected_routes as member_protected_routes, public_routes as member_public_routes,
    ClientAddressResolver, DefaultClientAddressResolver, MemberAuthHttpState, MemberProtectedState,
    MemberPublicState, MembersSessionResolver,
};
pub use store::{
    oauth_dry_run, require_member_tenant, resolve_member_tenant, Member, MemberAdmin,
    MemberIdentity, MemberLookup, MemberSessions, MemberStore, MemberTenantGate,
    MemberTenantPolicy, MemberWrites, MemoryMemberStore, SharedMembers, SharedWeChatLogin,
    WeChatLogin, WeChatLoginSlot, DEFAULT_MEMBER_TENANT,
};
pub use verification_service::{
    VerificationSendResult, VerificationService, VerificationServiceError, VerificationServiceSlot,
};

#[cfg(feature = "postgres")]
pub use pg_store::{PgMemberStore, PgVerificationChallengeStore, PgVerificationRateLimitStore};

use forge_admin_runtime::{
    button_seed, i18n_map, MenuContribution, MenuSeed, MenuSurface, MigrationContribution,
    MigrationFragment, PermissionContribution,
};
use forge_assembly::{ContributedModule, ModuleContributions};
use forge_kernel::module::{
    Module, ModuleDescriptor, ModuleInitContext, ModuleResult, ModuleShutdownContext,
};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

pub const MODULE_ID: &str = "forge.module.member";

#[derive(Clone)]
pub struct MemberStoreSlot(pub Arc<dyn MemberStore>);

pub const SCHEMA_BASELINE: &str = include_str!("migrations/0001_baseline.sql");

pub fn migration_fragments() -> Vec<MigrationFragment> {
    vec![MigrationFragment::new(
        1,
        "schema-baseline",
        SCHEMA_BASELINE,
    )]
}

fn permission_codes() -> Vec<&'static str> {
    vec!["member.read", "member.update"]
}

/// Permission codes contributed by this Module (host fixtures / coverage tests).
pub fn contributed_permission_codes() -> Vec<String> {
    permission_codes().into_iter().map(str::to_string).collect()
}

pub fn contributed_menu_seeds() -> Vec<MenuSeed> {
    let owner = MODULE_ID;
    vec![
        MenuSeed {
            id: "member".into(),
            surface: Some(MenuSurface::Capability),
            parent_id: None,
            title: "会员".into(),
            title_i18n: i18n_map("会员", "Members"),
            path: None,
            component_key: None,
            // Directories structure navigation only; codes ride on leaves/buttons.
            permission: None,
            menu_type: "dir".into(),
            sort: 22,
            owner_id: owner.into(),
            icon: Some("ri:group-line".into()),
            ..MenuSeed::default()
        },
        MenuSeed {
            id: "member.users".into(),
            surface: Some(MenuSurface::Capability),
            parent_id: Some("member".into()),
            title: "会员用户".into(),
            title_i18n: i18n_map("会员用户", "Member users"),
            path: Some("/member/users".into()),
            component_key: Some("member.users".into()),
            permission: Some("member.read".into()),
            menu_type: "menu".into(),
            sort: 1,
            owner_id: owner.into(),
            icon: Some("ri:group-line".into()),
            ..MenuSeed::default()
        },
        button_seed(
            "member.users",
            "member.update",
            "编辑会员",
            "Update member",
            1,
            owner,
            MenuSurface::Capability,
        ),
    ]
}

/// Lifecycle / Contribution owner. HTTP mounts use host `Member*State`.
pub struct MemberModule;

impl MemberModule {
    pub fn catalog_descriptor() -> ModuleDescriptor {
        ModuleDescriptor::new(MODULE_ID)
            .module_kind(forge_kernel::module::ModuleKind::Platform)
            .try_version(env!("CARGO_PKG_VERSION"))
            .expect("CARGO_PKG_VERSION must be valid semver")
            .provides("member.auth")
            .provides("payer.auth")
            .requires("integrations.vault")
    }

    /// Build the ADR-029 session resolver for host `member_session_required`.
    pub fn resolver(members: SharedMembers) -> Arc<dyn forge_auth::MemberSessionResolver> {
        Arc::new(MembersSessionResolver::new(members))
    }
}

pub fn build(
    members: MemberStoreSlot,
    wechat: WeChatLoginSlot,
    verification: VerificationServiceSlot,
) -> ModuleResult<Arc<dyn ContributedModule>> {
    // Slots required so host fail-closed; request path uses host-mounted State.
    let _ = (members, wechat, verification);
    Ok(Arc::new(MemberModule))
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
        Ok(ModuleContributions {
            migrations: MigrationContribution::from_fragments(MODULE_ID, migration_fragments()),
            menus: MenuContribution::from_seeds(contributed_menu_seeds()),
            permissions: PermissionContribution::from_codes(permission_codes()),
            admin_route_scopes: forge_admin_runtime::AdminRouteScopeContribution {
                scopes: vec![forge_admin_runtime::AdminRouteScope {
                    owner_id: MODULE_ID.into(),
                    prefixes: vec!["/admin/members".into()],
                }],
            },
            ..ModuleContributions::default()
        })
    }
}
