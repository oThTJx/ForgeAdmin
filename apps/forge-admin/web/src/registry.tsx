import { lazy, type ComponentType } from "react";

/**
 * GENERATED FILE — do not edit by hand.
 * Source: apps/forge-admin/web/src/spec/admin-schema.json
 * SHA-256: a17d68ba00cdec929023932e58733b09b3829007969ac3f16c49f8fcfe381576
 *
 * componentKey → page. Module UI under src/admin/modules/<name> is imported only
 * when the active schema includes that module's resource/component_key.
 */
export const componentRegistry: Record<string, ComponentType> = {
  "biz.crm.activities": lazy(() =>
    import("./pages/crm").then((m) => ({ default: m.CrmActivitiesPage })),
  ),
  "biz.crm.contacts": lazy(() =>
    import("./pages/crm").then((m) => ({ default: m.CrmContactsPage })),
  ),
  "biz.crm.customers": lazy(() =>
    import("./pages/crm").then((m) => ({ default: m.CrmCustomersPage })),
  ),
  "biz.crm.opportunities": lazy(() =>
    import("./pages/crm").then((m) => ({ default: m.CrmOpportunitiesPage })),
  ),
  "biz.crm.products": lazy(() =>
    import("./pages/crm").then((m) => ({ default: m.CrmProductsPage })),
  ),
  "biz.distribution": lazy(() =>
    import("./pages/distribution").then((m) => ({
      default: m.DistributionPlanList,
    })),
  ),
  "biz.mall": lazy(() =>
    import("./pages/mall").then((m) => ({ default: m.MallOrderList })),
  ),
  "biz.orders": lazy(() =>
    import("./pages/orders").then((m) => ({ default: m.OrderList })),
  ),
  dashboard: lazy(() =>
    import("./pages/dashboard").then((m) => ({ default: m.DashboardPage })),
  ),
  "member.users": lazy(() =>
    import("./pages/members").then((m) => ({ default: m.MembersPage })),
  ),
  "monitor.audit": lazy(() =>
    import("./pages/audit").then((m) => ({ default: m.AuditPage })),
  ),
  "monitor.login_logs": lazy(() =>
    import("./pages/login-logs").then((m) => ({ default: m.LoginLogsPage })),
  ),
  "monitor.server": lazy(() =>
    import("./pages/server-monitor").then((m) => ({ default: m.ServerMonitorPage })),
  ),
  "monitor.sessions": lazy(() =>
    import("./pages/sessions").then((m) => ({ default: m.SessionsPage })),
  ),
  "ops.assistant": lazy(() =>
    import("./pages/assistant").then((m) => ({ default: m.AssistantPage })),
  ),
  "ops.files": lazy(() =>
    import("./pages/files").then((m) => ({ default: m.FilesPage })),
  ),
  "ops.jobs": lazy(() =>
    import("./pages/jobs").then((m) => ({ default: m.JobsPage })),
  ),
  "ops.kb": lazy(() =>
    import("./pages/kb").then((m) => ({ default: m.KbPage })),
  ),
  "ops.mcp": lazy(() =>
    import("./pages/mcp").then((m) => ({ default: m.McpPage })),
  ),
  "ops.messaging.campaigns": lazy(() =>
    import("./pages/messaging").then((m) => ({ default: m.MessagingCampaignsPage })),
  ),
  "ops.messaging.deliveries": lazy(() =>
    import("./pages/messaging").then((m) => ({ default: m.MessagingDeliveriesPage })),
  ),
  "ops.messaging.inbox": lazy(() =>
    import("./pages/messaging").then((m) => ({ default: m.MessagingInboxPage })),
  ),
  "ops.runs": lazy(() =>
    import("./pages/runs").then((m) => ({ default: m.RunsPage })),
  ),
  profile: lazy(() =>
    import("./pages/profile").then((m) => ({ default: m.ProfilePage })),
  ),
  "system.depts": lazy(() =>
    import("./pages/depts").then((m) => ({ default: m.DeptsPage })),
  ),
  "system.dicts": lazy(() =>
    import("./pages/dicts").then((m) => ({ default: m.DictsPage })),
  ),
  "system.infra.ai.models": lazy(() =>
    import("./pages/ai").then((m) => ({ default: m.AiModelsPage })),
  ),
  "system.infra.ai.providers": lazy(() =>
    import("./pages/ai").then((m) => ({ default: m.AiProvidersPage })),
  ),
  "system.infra.ai.routing": lazy(() =>
    import("./pages/ai").then((m) => ({ default: m.AiRoutingPage })),
  ),
  "system.infra.channels": lazy(() =>
    import("./pages/integrations").then((m) => ({ default: m.ChannelsConfigPage })),
  ),
  "system.infra.mail": lazy(() =>
    import("./pages/integrations").then((m) => ({ default: m.MailConfigPage })),
  ),
  "system.infra.payment": lazy(() =>
    import("./pages/integrations").then((m) => ({ default: m.PaymentConfigPage })),
  ),
  "system.infra.sms": lazy(() =>
    import("./pages/integrations").then((m) => ({ default: m.SmsConfigPage })),
  ),
  "system.infra.storage": lazy(() =>
    import("./pages/integrations").then((m) => ({ default: m.StorageConfigPage })),
  ),
  "system.menus": lazy(() =>
    import("./pages/menus").then((m) => ({ default: m.MenusPage })),
  ),
  "system.params": lazy(() =>
    import("./pages/params").then((m) => ({ default: m.ParamsPage })),
  ),
  "system.roles": lazy(() =>
    import("./pages/roles").then((m) => ({ default: m.RolesPage })),
  ),
  "system.users": lazy(() =>
    import("./pages/users").then((m) => ({ default: m.UsersPage })),
  ),
};
