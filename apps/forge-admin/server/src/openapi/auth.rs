//! System auth / session / admin OpenAPI routes.

use forge_web_axum::OpenApiBuilder;
use http::Method;

use super::common::{protected, public_op};

/// System plugin public + protected routes.
pub fn document_system_routes(builder: OpenApiBuilder) -> OpenApiBuilder {
    builder
        .operation(
            Method::GET,
            "/auth/login-config",
            public_op(
                "authLoginConfig",
                "Login form requirements (captcha)",
                "auth",
            ),
        )
        .operation(
            Method::GET,
            "/auth/captcha",
            public_op(
                "authCaptcha",
                "Issue a slider captcha challenge (background + piece PNG, single use)",
                "auth",
            ),
        )
        .operation(
            Method::POST,
            "/auth/captcha/verify",
            public_op(
                "authCaptchaVerify",
                "Verify slider offset and mint a one-time login ticket",
                "auth",
            ),
        )
        .operation(
            Method::POST,
            "/auth/login",
            public_op("authLogin", "Login", "auth")
                .json_request("LoginRequest")
                .json_response("200", "LoginResponse"),
        )
        .operation(
            Method::POST,
            "/auth/mfa/challenge",
            public_op(
                "authMfaChallenge",
                "Complete MFA after password login (issues session)",
                "auth",
            )
            .json_request("MfaChallengeRequest")
            .json_response("200", "LoginResponse"),
        )
        .operation(
            Method::POST,
            "/auth/mfa/webauthn/assert/begin",
            public_op(
                "authWebAuthnAssertBegin",
                "Begin WebAuthn assertion during MFA login",
                "auth",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::POST,
            "/auth/mfa/webauthn/assert/finish",
            public_op(
                "authWebAuthnAssertFinish",
                "Finish WebAuthn assertion and issue session",
                "auth",
            )
            .json_response("200", "LoginResponse"),
        )
        .operation(
            Method::GET,
            "/auth/me",
            protected("authMe", "Current session user", "auth", "session")
                .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::POST,
            "/auth/logout",
            protected("authLogout", "Logout", "auth", "session").json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            "/auth/change-password",
            protected("authChangePassword", "Change password", "auth", "session")
                .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            "/auth/reauth",
            protected(
                "authReauth",
                "Re-verify password without rotating the session (lock screen)",
                "auth",
                "session",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            "/auth/locale",
            protected("authSetLocale", "Set UI locale", "auth", "session")
                .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::GET,
            "/auth/mfa/status",
            protected("authMfaStatus", "MFA enrollment status", "auth", "session")
                .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::POST,
            "/auth/mfa/totp/enroll",
            protected("authTotpEnroll", "Start TOTP enrollment", "auth", "session")
                .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::POST,
            "/auth/mfa/totp/confirm",
            protected(
                "authTotpConfirm",
                "Confirm TOTP with first code",
                "auth",
                "session",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            "/auth/mfa/totp/disable",
            protected("authTotpDisable", "Disable TOTP MFA", "auth", "session")
                .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            "/auth/mfa/webauthn/register/begin",
            protected(
                "authWebAuthnRegisterBegin",
                "Begin WebAuthn registration",
                "auth",
                "session",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::POST,
            "/auth/mfa/webauthn/register/finish",
            protected(
                "authWebAuthnRegisterFinish",
                "Finish WebAuthn registration",
                "auth",
                "session",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            "/auth/mfa/webauthn/register/soft",
            protected(
                "authWebAuthnRegisterSoft",
                "Loopback-only soft WebAuthn enroll (demo ceremony)",
                "auth",
                "session",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::DELETE,
            "/auth/mfa/webauthn/{id}",
            protected(
                "authWebAuthnRevoke",
                "Revoke a WebAuthn credential",
                "auth",
                "session",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/security/api-keys",
            protected(
                "listApiKeys",
                "List API keys for the current user",
                "system",
                "session",
            )
            .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/security/api-keys",
            protected(
                "issueApiKey",
                "Issue an API key (plaintext shown once)",
                "system",
                "session",
            )
            .json_request("ApiKeyIssueRequest")
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::DELETE,
            "/admin/security/api-keys/{id}",
            protected("revokeApiKey", "Revoke an API key", "system", "session")
                .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/access",
            protected(
                "adminAccessCheck",
                "Authorize resource action for current user",
                "system",
                "session",
            )
            .query_param("resource", "Resource id")
            .query_param("action", "create|update|delete|list|…")
            .json_response("200", "AccessResponse"),
        )
        .operation(
            Method::GET,
            "/admin/menus/tree",
            protected("adminMenusTree", "Visible menu tree", "system", "session")
                .json_response("200", "MenuTree"),
        )
        .operation(
            Method::GET,
            "/admin/dashboard",
            protected(
                "adminDashboard",
                "Dashboard counters, exact login trend, role distribution, and recent logins",
                "system",
                "system.monitor.access",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/system/monitor",
            protected(
                "adminSystemMonitor",
                "Host and process telemetry",
                "system",
                "system.monitor.access",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/security/status",
            protected(
                "securityStatus",
                "Enterprise auth surface status (Beta grades)",
                "system",
                "session",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/tenants",
            protected(
                "listTenants",
                "List tenants with user/department counts",
                "system",
                "system.tenant.access",
            )
            .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/tenants",
            protected(
                "createTenant",
                "Create a tenant (server generates the id when omitted)",
                "system",
                "system.tenant.create",
            )
            .json_request("RecordEnvelope")
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::PUT,
            "/admin/tenants/{id}",
            protected(
                "updateTenant",
                "Update a tenant name/status/description",
                "system",
                "system.tenant.update",
            )
            .json_request("RecordEnvelope")
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::DELETE,
            "/admin/tenants/{id}",
            protected(
                "deleteTenant",
                "Delete an unreferenced tenant",
                "system",
                "system.tenant.delete",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/users",
            protected("listUsers", "List users", "system", "system.user.access")
                .list_query()
                .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/users",
            protected("createUser", "Create user", "system", "system.user.create")
                .json_request("RecordEnvelope")
                .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::PUT,
            "/admin/users/{id}",
            protected("updateUser", "Update user", "system", "system.user.update")
                .json_request("RecordEnvelope")
                .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::DELETE,
            "/admin/users/{id}",
            protected("deleteUser", "Delete user", "system", "system.user.delete")
                .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/users/{id}/reset-password",
            protected(
                "resetUserPassword",
                "Reset user password",
                "system",
                "system.user.update",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/roles",
            protected("listRoles", "List roles", "system", "system.role.access")
                .list_query()
                .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/roles",
            protected("createRole", "Create role", "system", "system.role.update")
                .json_request("RecordEnvelope")
                .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::PUT,
            "/admin/roles/{id}",
            protected("updateRole", "Update role", "system", "system.role.update")
                .json_request("RecordEnvelope")
                .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::DELETE,
            "/admin/roles/{id}",
            protected("deleteRole", "Delete role", "system", "system.role.delete")
                .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/permission-codes",
            protected(
                "listPermissionCodes",
                "List permission codes",
                "system",
                "system.role.access",
            )
            .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/permission-tree",
            protected(
                "adminPermissionTree",
                "Full menu permission tree (pages and buttons) for role grants",
                "system",
                "system.role.access",
            )
            .json_response("200", "MenuTree"),
        )
        .operation(
            Method::GET,
            "/admin/menus",
            protected(
                "listMenus",
                "List all menus (management; system.menu.access or system.role.access)",
                "system",
                "system.menu.access|system.role.access",
            )
            .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/menus",
            protected("createMenu", "Create menu", "system", "system.menu.update")
                .json_request("MenuWrite")
                .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::PUT,
            "/admin/menus/{id}",
            protected("updateMenu", "Update menu", "system", "system.menu.update")
                .json_request("MenuWrite")
                .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::DELETE,
            "/admin/menus/{id}",
            protected("deleteMenu", "Delete menu", "system", "system.menu.delete")
                .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::PUT,
            "/admin/menus/reorder",
            protected(
                "reorderMenus",
                "Reorder sibling menus",
                "system",
                "system.menu.update",
            )
            .json_request("MenuReorderRequest")
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/depts",
            protected(
                "listDepts",
                "List departments",
                "system",
                "system.dept.access",
            )
            .list_query()
            .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/depts",
            protected(
                "createDept",
                "Create department",
                "system",
                "system.dept.update",
            )
            .json_request("RecordEnvelope")
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::PUT,
            "/admin/depts/{id}",
            protected(
                "updateDept",
                "Update department",
                "system",
                "system.dept.update",
            )
            .json_request("RecordEnvelope")
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::DELETE,
            "/admin/depts/{id}",
            protected(
                "deleteDept",
                "Delete department",
                "system",
                "system.dept.delete",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/dict-types",
            protected(
                "listDictTypes",
                "List dict types",
                "system",
                "system.dict.access",
            )
            .list_query()
            .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/dict-types",
            protected(
                "createDictType",
                "Create dict type",
                "system",
                "system.dict.update",
            )
            .json_request("RecordEnvelope")
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::PUT,
            "/admin/dict-types/{id}",
            protected(
                "updateDictType",
                "Update dict type",
                "system",
                "system.dict.update",
            )
            .json_request("RecordEnvelope")
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::DELETE,
            "/admin/dict-types/{id}",
            protected(
                "deleteDictType",
                "Delete dict type",
                "system",
                "system.dict.delete",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/dict-items",
            protected(
                "listDictItems",
                "List dict items",
                "system",
                "system.dict.access",
            )
            .list_query()
            .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/dict-items",
            protected(
                "createDictItem",
                "Create dict item",
                "system",
                "system.dict.update",
            )
            .json_request("RecordEnvelope")
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::PUT,
            "/admin/dict-items/{id}",
            protected(
                "updateDictItem",
                "Update dict item",
                "system",
                "system.dict.update",
            )
            .json_request("RecordEnvelope")
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::DELETE,
            "/admin/dict-items/{id}",
            protected(
                "deleteDictItem",
                "Delete dict item",
                "system",
                "system.dict.delete",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/login-logs",
            protected(
                "listLoginLogs",
                "Login logs",
                "system",
                "system.login_log.access",
            )
            .list_query()
            .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/sessions",
            protected(
                "listSessions",
                "List sessions",
                "system",
                "system.session.access",
            )
            .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::DELETE,
            "/admin/sessions/{id}",
            protected(
                "kickSession",
                "Kick session",
                "system",
                "system.session.kick",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/session/tenant",
            protected(
                "bindSessionTenant",
                "Rebind the session to a tenant or Global (rotates the session token)",
                "system",
                "session",
            )
            .json_request("RecordEnvelope")
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/apps",
            protected(
                "listGrantedApps",
                "Applications granted to the current session for the effective tenant (ADR-030)",
                "system",
                "session",
            )
            .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/app-catalog",
            protected(
                "getAppCatalog",
                "Read-only applications and hosted modules of this deployment (ADR-030)",
                "system",
                "session",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/session/app",
            protected(
                "bindSessionApp",
                "Bind a granted application to the session (rotates the session token)",
                "system",
                "session",
            )
            .json_request("RecordEnvelope")
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/products/mine",
            protected(
                "listMyProducts",
                "Products the current session may enter (session scope)",
                "system",
                "session",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/session/product",
            protected(
                "bindSessionProduct",
                "Bind a granted product to the session (rotates the session token)",
                "system",
                "session",
            )
            .json_request("RecordEnvelope")
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/users/{id}/apps",
            protected(
                "listUserApps",
                "Application grants of one user for the effective tenant (ADR-030)",
                "system",
                "system.user.access",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/users/{id}/apps",
            protected(
                "assignUserApp",
                "Grant a catalog application to a user (invalidates their sessions)",
                "system",
                "system.user.update",
            )
            .json_request("RecordEnvelope")
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::DELETE,
            "/admin/users/{id}/apps/{app_key}",
            protected(
                "removeUserApp",
                "Remove an application grant (invalidates the user's sessions)",
                "system",
                "system.user.update",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/audit",
            protected("listAuditLog", "Write audit log", "system", "audit.read")
                .query_param("resource_id", "Filter by resource id")
                .query_param("action", "Filter by action")
                .query_param("actor_user_id", "Filter by actor")
                .query_param("limit", "Page size (1-500)")
                .query_param("offset", "Page offset")
                .json_response("200", "AuditListEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/audit/export",
            protected(
                "exportAuditLog",
                "Export filtered audit log (csv|json, up to 10000 rows)",
                "system",
                "audit.read",
            )
            .query_param("format", "csv or json")
            .query_param("resource_id", "Filter by resource id")
            .query_param("action", "Filter by action")
            .query_param("actor_user_id", "Filter by actor")
            .response("200", "CSV or JSON attachment"),
        )
        .operation(
            Method::GET,
            "/admin/meta",
            protected(
                "adminMetaDocument",
                "Authorized Admin metadata document",
                "system",
                "session",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/meta/resources",
            protected(
                "adminMetaResources",
                "Authorized Admin resource metadata list",
                "system",
                "session",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/meta/resources/{id}",
            protected(
                "adminMetaResource",
                "Authorized Admin resource metadata",
                "system",
                "session",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/saved-views",
            protected(
                "listSavedViews",
                "List saved views for a resource",
                "system",
                "session",
            )
            .query_param("resource", "Resource id")
            .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/saved-views",
            protected(
                "createSavedView",
                "Create a saved view",
                "system",
                "session",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::PATCH,
            "/admin/saved-views/{id}",
            protected("patchSavedView", "Patch a saved view", "system", "session")
                .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::DELETE,
            "/admin/saved-views/{id}",
            protected(
                "deleteSavedView",
                "Delete a saved view",
                "system",
                "session",
            )
            .json_response("200", "OkEnvelope"),
        )
}
