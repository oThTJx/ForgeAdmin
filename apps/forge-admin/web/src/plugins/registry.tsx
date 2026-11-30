import { lazy, type ComponentType } from "react";

/**
 * Frontend componentKey → page component. Pages are lazy-loaded so the initial
 * bundle only ships the shell; each admin page is fetched on first open.
 *
 * Builtin keys (system/ops) pair with `apps/forge-admin/plugins/*`.
 * Business keys: `biz.orders*` → `plugins/forge-plugin-orders` (feature `orders`);
 * `biz.crm.*` → `plugins/forge-plugin-crm` (feature `crm`).
 */
export const componentRegistry: Record<string, ComponentType> = {
  dashboard: lazy(() =>
    import("../pages/dashboard").then((m) => ({ default: m.DashboardPage })),
  ),
  "system.users": lazy(() =>
    import("../pages/users").then((m) => ({ default: m.UsersPage })),
  ),
  "system.roles": lazy(() =>
    import("../pages/roles").then((m) => ({ default: m.RolesPage })),
  ),
  "system.menus": lazy(() =>
    import("../pages/menus").then((m) => ({ default: m.MenusPage })),
  ),
  "system.depts": lazy(() =>
    import("../pages/depts").then((m) => ({ default: m.DeptsPage })),
  ),
  "system.dicts": lazy(() =>
    import("../pages/dicts").then((m) => ({ default: m.DictsPage })),
  ),
  "system.params": lazy(() =>
    import("../pages/params").then((m) => ({ default: m.ParamsPage })),
  ),
  "monitor.sessions": lazy(() =>
    import("../pages/sessions").then((m) => ({ default: m.SessionsPage })),
  ),
  "monitor.login_logs": lazy(() =>
    import("../pages/login-logs").then((m) => ({ default: m.LoginLogsPage })),
  ),
  "monitor.audit": lazy(() =>
    import("../pages/audit").then((m) => ({ default: m.AuditPage })),
  ),
  "monitor.server": lazy(() =>
    import("../pages/server-monitor").then((m) => ({ default: m.ServerMonitorPage })),
  ),
  "ops.jobs": lazy(() =>
    import("../pages/jobs").then((m) => ({ default: m.JobsPage })),
  ),
  "ops.files": lazy(() =>
    import("../pages/files").then((m) => ({ default: m.FilesPage })),
  ),
  "biz.orders": lazy(() =>
    import("../pages/orders").then((m) => ({ default: m.OrderList })),
  ),
  "biz.orders.create": lazy(() =>
    import("../pages/orders").then((m) => ({ default: m.OrderCreate })),
  ),
  "biz.orders.edit": lazy(() =>
    import("../pages/orders").then((m) => ({ default: m.OrderEdit })),
  ),
  "biz.orders.show": lazy(() =>
    import("../pages/orders").then((m) => ({ default: m.OrderShow })),
  ),
  "biz.crm.customers": lazy(() =>
    import("../pages/crm").then((m) => ({ default: m.CrmCustomersPage })),
  ),
  "biz.crm.contacts": lazy(() =>
    import("../pages/crm").then((m) => ({ default: m.CrmContactsPage })),
  ),
  "biz.crm.opportunities": lazy(() =>
    import("../pages/crm").then((m) => ({ default: m.CrmOpportunitiesPage })),
  ),
  "biz.crm.activities": lazy(() =>
    import("../pages/crm").then((m) => ({ default: m.CrmActivitiesPage })),
  ),
  "biz.crm.products": lazy(() =>
    import("../pages/crm").then((m) => ({ default: m.CrmProductsPage })),
  ),
  profile: lazy(() =>
    import("../pages/profile").then((m) => ({ default: m.ProfilePage })),
  ),
};
