import type { ComponentType } from "react";
import { AuditPage } from "../pages/audit";
import { DashboardPage } from "../pages/dashboard";
import { DeptsPage } from "../pages/depts";
import { DictsPage } from "../pages/dicts";
import { FilesPage } from "../pages/files";
import { JobsPage } from "../pages/jobs";
import { LoginLogsPage } from "../pages/login-logs";
import { MenusPage } from "../pages/menus";
import {
  OrderCreate,
  OrderEdit,
  OrderList,
  OrderShow,
} from "../pages/orders";
import { ParamsPage } from "../pages/params";
import { ProfilePage } from "../pages/profile";
import { RolesPage } from "../pages/roles";
import { SessionsPage } from "../pages/sessions";
import { UsersPage } from "../pages/users";

/** Frontend componentKey → page component type (not pre-created elements). */
export const componentRegistry: Record<string, ComponentType> = {
  dashboard: DashboardPage,
  "system.users": UsersPage,
  "system.roles": RolesPage,
  "system.menus": MenusPage,
  "system.depts": DeptsPage,
  "system.dicts": DictsPage,
  "system.params": ParamsPage,
  "monitor.sessions": SessionsPage,
  "monitor.login_logs": LoginLogsPage,
  "monitor.audit": AuditPage,
  "ops.jobs": JobsPage,
  "ops.files": FilesPage,
  "biz.orders": OrderList,
  "biz.orders.create": OrderCreate,
  "biz.orders.edit": OrderEdit,
  "biz.orders.show": OrderShow,
  profile: ProfilePage,
};
