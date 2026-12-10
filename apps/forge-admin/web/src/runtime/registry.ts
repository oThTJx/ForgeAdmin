import type { ComponentType } from "react";
import { createLazyPage } from "./lazy-page";
import { installRegistry } from "@/runtime/registry-handle";

/**
 * GENERATED FILE — do not edit by hand.
 * Source: apps/forge-admin/web/src/spec/admin-schema.json
 * SHA-256: 46514dabc12aee16f1992311071067b2c22c7fe37d587f89aaeca2d4a924e052
 *
 * componentKey → page. Module UI under src/admin/modules/<name> is imported only
 * when the active schema includes that module's resource/component_key.
 */
const page_biz_crm_activities = createLazyPage(() =>
    import("../pages/crm").then((m) => m.CrmActivitiesPage),
  );
const page_biz_crm_contacts = createLazyPage(() =>
    import("../pages/crm").then((m) => m.CrmContactsPage),
  );
const page_biz_crm_customers = createLazyPage(() =>
    import("../pages/crm").then((m) => m.CrmCustomersPage),
  );
const page_biz_crm_opportunities = createLazyPage(() =>
    import("../pages/crm").then((m) => m.CrmOpportunitiesPage),
  );
const page_biz_crm_products = createLazyPage(() =>
    import("../pages/crm").then((m) => m.CrmProductsPage),
  );
const page_biz_orders = createLazyPage(() =>
    import("../pages/orders").then((m) => m.OrderList),
  );
const page_dashboard = createLazyPage(() =>
    import("../pages/dashboard").then((m) => m.DashboardPage),
  );
const page_member_users = createLazyPage(() =>
    import("../pages/members").then((m) => m.MembersPage),
  );
const page_monitor_audit = createLazyPage(() =>
    import("../pages/audit").then((m) => m.AuditPage),
  );
const page_monitor_login_logs = createLazyPage(() =>
    import("../pages/login-logs").then((m) => m.LoginLogsPage),
  );
const page_monitor_server = createLazyPage(() =>
    import("../pages/server-monitor").then((m) => m.ServerMonitorPage),
  );
const page_monitor_sessions = createLazyPage(() =>
    import("../pages/sessions").then((m) => m.SessionsPage),
  );
const page_ops_assistant = createLazyPage(() =>
    import("../pages/assistant").then((m) => m.AssistantPage),
  );
const page_ops_files = createLazyPage(() =>
    import("../pages/files").then((m) => m.FilesPage),
  );
const page_ops_jobs = createLazyPage(() =>
    import("../pages/jobs").then((m) => m.JobsPage),
  );
const page_ops_kb = createLazyPage(() =>
    import("../pages/kb").then((m) => m.KbPage),
  );
const page_ops_messaging_campaigns = createLazyPage(() =>
    import("../pages/messaging").then((m) => m.MessagingCampaignsPage),
  );
const page_ops_messaging_deliveries = createLazyPage(() =>
    import("../pages/messaging").then((m) => m.MessagingDeliveriesPage),
  );
const page_ops_messaging_inbox = createLazyPage(() =>
    import("../pages/messaging").then((m) => m.MessagingInboxPage),
  );
const page_ops_runs = createLazyPage(() =>
    import("../pages/runs").then((m) => m.RunsPage),
  );
const page_profile = createLazyPage(() =>
    import("../pages/profile").then((m) => m.ProfilePage),
  );
const page_system_depts = createLazyPage(() =>
    import("../pages/depts").then((m) => m.DeptsPage),
  );
const page_system_dicts = createLazyPage(() =>
    import("../pages/dicts").then((m) => m.DictsPage),
  );
const page_system_infra_ai_connections = createLazyPage(() =>
    import("../pages/ai").then((m) => m.AiConnectionsPage),
  );
const page_system_infra_ai_invocations = createLazyPage(() =>
    import("../pages/ai").then((m) => m.AiInvocationsPage),
  );
const page_system_infra_ai_models = createLazyPage(() =>
    import("../pages/ai").then((m) => m.AiModelsPage),
  );
const page_system_infra_ai_overview = createLazyPage(() =>
    import("../pages/ai").then((m) => m.AiOverviewPage),
  );
const page_system_infra_ai_prompts = createLazyPage(() =>
    import("../pages/ai").then((m) => m.AiPromptsPage),
  );
const page_system_infra_ai_routes = createLazyPage(() =>
    import("../pages/ai").then((m) => m.AiRoutesPage),
  );
const page_system_infra_ai_usage = createLazyPage(() =>
    import("../pages/ai").then((m) => m.AiUsagePage),
  );
const page_system_infra_channels = createLazyPage(() =>
    import("../pages/integrations").then((m) => m.ChannelsConfigPage),
  );
const page_system_infra_mail = createLazyPage(() =>
    import("../pages/integrations").then((m) => m.MailConfigPage),
  );
const page_system_infra_payment = createLazyPage(() =>
    import("../pages/payment").then((m) => m.PaymentConfigPage),
  );
const page_system_infra_payment_operations = createLazyPage(() =>
    import("../pages/payment").then((m) => m.PaymentOperationsPage),
  );
const page_system_infra_sms = createLazyPage(() =>
    import("../pages/integrations").then((m) => m.SmsConfigPage),
  );
const page_system_infra_storage = createLazyPage(() =>
    import("../pages/integrations").then((m) => m.StorageConfigPage),
  );
const page_system_menus = createLazyPage(() =>
    import("../pages/menus").then((m) => m.MenusPage),
  );
const page_system_params = createLazyPage(() =>
    import("../pages/params").then((m) => m.ParamsPage),
  );
const page_system_roles = createLazyPage(() =>
    import("../pages/roles").then((m) => m.RolesPage),
  );
const page_system_users = createLazyPage(() =>
    import("../pages/users").then((m) => m.UsersPage),
  );

export const componentRegistry: Record<string, ComponentType> = {
  "biz.crm.activities": page_biz_crm_activities.Component,
  "biz.crm.contacts": page_biz_crm_contacts.Component,
  "biz.crm.customers": page_biz_crm_customers.Component,
  "biz.crm.opportunities": page_biz_crm_opportunities.Component,
  "biz.crm.products": page_biz_crm_products.Component,
  "biz.orders": page_biz_orders.Component,
  dashboard: page_dashboard.Component,
  "member.users": page_member_users.Component,
  "monitor.audit": page_monitor_audit.Component,
  "monitor.login_logs": page_monitor_login_logs.Component,
  "monitor.server": page_monitor_server.Component,
  "monitor.sessions": page_monitor_sessions.Component,
  "ops.assistant": page_ops_assistant.Component,
  "ops.files": page_ops_files.Component,
  "ops.jobs": page_ops_jobs.Component,
  "ops.kb": page_ops_kb.Component,
  "ops.messaging.campaigns": page_ops_messaging_campaigns.Component,
  "ops.messaging.deliveries": page_ops_messaging_deliveries.Component,
  "ops.messaging.inbox": page_ops_messaging_inbox.Component,
  "ops.runs": page_ops_runs.Component,
  profile: page_profile.Component,
  "system.depts": page_system_depts.Component,
  "system.dicts": page_system_dicts.Component,
  "system.infra.ai.connections": page_system_infra_ai_connections.Component,
  "system.infra.ai.invocations": page_system_infra_ai_invocations.Component,
  "system.infra.ai.models": page_system_infra_ai_models.Component,
  "system.infra.ai.overview": page_system_infra_ai_overview.Component,
  "system.infra.ai.prompts": page_system_infra_ai_prompts.Component,
  "system.infra.ai.routes": page_system_infra_ai_routes.Component,
  "system.infra.ai.usage": page_system_infra_ai_usage.Component,
  "system.infra.channels": page_system_infra_channels.Component,
  "system.infra.mail": page_system_infra_mail.Component,
  "system.infra.payment": page_system_infra_payment.Component,
  "system.infra.payment.operations": page_system_infra_payment_operations.Component,
  "system.infra.sms": page_system_infra_sms.Component,
  "system.infra.storage": page_system_infra_storage.Component,
  "system.menus": page_system_menus.Component,
  "system.params": page_system_params.Component,
  "system.roles": page_system_roles.Component,
  "system.users": page_system_users.Component,
};

/**
 * Same loader state as componentRegistry. Menu intent (hover / focus) preloads
 * through this map, so navigating after it resolves commits the page without a
 * Suspense fallback frame.
 */
export const componentPreloaders: Record<string, () => Promise<void>> = {
  "biz.crm.activities": page_biz_crm_activities.preload,
  "biz.crm.contacts": page_biz_crm_contacts.preload,
  "biz.crm.customers": page_biz_crm_customers.preload,
  "biz.crm.opportunities": page_biz_crm_opportunities.preload,
  "biz.crm.products": page_biz_crm_products.preload,
  "biz.orders": page_biz_orders.preload,
  dashboard: page_dashboard.preload,
  "member.users": page_member_users.preload,
  "monitor.audit": page_monitor_audit.preload,
  "monitor.login_logs": page_monitor_login_logs.preload,
  "monitor.server": page_monitor_server.preload,
  "monitor.sessions": page_monitor_sessions.preload,
  "ops.assistant": page_ops_assistant.preload,
  "ops.files": page_ops_files.preload,
  "ops.jobs": page_ops_jobs.preload,
  "ops.kb": page_ops_kb.preload,
  "ops.messaging.campaigns": page_ops_messaging_campaigns.preload,
  "ops.messaging.deliveries": page_ops_messaging_deliveries.preload,
  "ops.messaging.inbox": page_ops_messaging_inbox.preload,
  "ops.runs": page_ops_runs.preload,
  profile: page_profile.preload,
  "system.depts": page_system_depts.preload,
  "system.dicts": page_system_dicts.preload,
  "system.infra.ai.connections": page_system_infra_ai_connections.preload,
  "system.infra.ai.invocations": page_system_infra_ai_invocations.preload,
  "system.infra.ai.models": page_system_infra_ai_models.preload,
  "system.infra.ai.overview": page_system_infra_ai_overview.preload,
  "system.infra.ai.prompts": page_system_infra_ai_prompts.preload,
  "system.infra.ai.routes": page_system_infra_ai_routes.preload,
  "system.infra.ai.usage": page_system_infra_ai_usage.preload,
  "system.infra.channels": page_system_infra_channels.preload,
  "system.infra.mail": page_system_infra_mail.preload,
  "system.infra.payment": page_system_infra_payment.preload,
  "system.infra.payment.operations": page_system_infra_payment_operations.preload,
  "system.infra.sms": page_system_infra_sms.preload,
  "system.infra.storage": page_system_infra_storage.preload,
  "system.menus": page_system_menus.preload,
  "system.params": page_system_params.preload,
  "system.roles": page_system_roles.preload,
  "system.users": page_system_users.preload,
};

// Hand the tables to the runtime so menu state, prefetch and the shell manifest
// can query them without importing this file (which imports every page).
installRegistry({ registry: componentRegistry, preloaders: componentPreloaders });
