import { defineAsyncComponent, type Component } from "vue";

export const registry: Record<string, Component> = {
  dashboard: defineAsyncComponent(() => import("./views/DashboardView.vue")),
  "system.users": defineAsyncComponent(() => import("./views/UsersView.vue")),
  "system.roles": defineAsyncComponent(() => import("./views/RolesView.vue")),
  "system.menus": defineAsyncComponent(() => import("./views/MenusView.vue")),
  "system.depts": defineAsyncComponent(() => import("./views/DeptsView.vue")),
  "system.dicts": defineAsyncComponent(() => import("./views/DictsView.vue")),
  "system.params": defineAsyncComponent(() => import("./views/ParamsView.vue")),
  "monitor.sessions": defineAsyncComponent(() => import("./views/SessionsView.vue")),
  "monitor.login_logs": defineAsyncComponent(() => import("./views/LoginLogsView.vue")),
  "monitor.audit": defineAsyncComponent(() => import("./views/AuditView.vue")),
  "monitor.server": defineAsyncComponent(() => import("./views/MonitorView.vue")),
  "ops.jobs": defineAsyncComponent(() => import("./views/JobsView.vue")),
  "ops.files": defineAsyncComponent(() => import("./views/FilesView.vue")),
  "biz.orders": defineAsyncComponent(() => import("./views/OrdersView.vue")),
  "biz.crm.customers": defineAsyncComponent(() => import("./views/CrmCustomersView.vue")),
  "biz.crm.contacts": defineAsyncComponent(() => import("./views/CrmContactsView.vue")),
  "biz.crm.opportunities": defineAsyncComponent(() => import("./views/CrmOpportunitiesView.vue")),
  "biz.crm.activities": defineAsyncComponent(() => import("./views/CrmActivitiesView.vue")),
  "biz.crm.products": defineAsyncComponent(() => import("./views/CrmProductsView.vue")),
  profile: defineAsyncComponent(() => import("./views/ProfileView.vue")),
};
