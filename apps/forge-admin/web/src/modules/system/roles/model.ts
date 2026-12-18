/**
 * Pure helpers behind the role page: which menu nodes a fresh role starts
 * with and the write body the editor submits. Roles are deployment or tenant
 * scoped (no product binding); built-in Owner/template rows stay read-only.
 */

import type { TreeDataNode } from "antd";
import type { AdminRoleRow, AdminRoleWrite } from "@/core/http/admin-api";
import type { MenuNode } from "@/core/menu/model";

/** One-argument translator: the locale dictionaries own every user-facing key. */
export type RoleTranslator = (key: string) => string;

/** Scopes the editor offers without a department picker. */
export const ROLE_DATA_SCOPES = ["all", "dept_and_sub", "dept", "self"] as const;

export type RoleDataScope = (typeof ROLE_DATA_SCOPES)[number] | "custom";

/** Every node of the menu forest in pre-order (directories, pages, buttons). */
export function flattenMenuTree(nodes: readonly MenuNode[]): MenuNode[] {
  const out: MenuNode[] = [];
  const walk = (list: readonly MenuNode[]) => {
    for (const node of list) {
      out.push(node);
      if (node.children?.length) walk(node.children);
    }
  };
  walk(nodes);
  return out;
}

/**
 * Grants of a fresh role: every node of the product-scoped tree, directories
 * and buttons included (a button is a grant target, not decoration).
 */
export function defaultMenuSelection(nodes: readonly MenuNode[]): string[] {
  return flattenMenuTree(nodes).map((node) => node.id);
}

/** antd tree data with localized titles; the backend already scoped the set. */
export function roleMenuTreeData(
  nodes: readonly MenuNode[],
  locale: string,
): TreeDataNode[] {
  return nodes.map((node) => ({
    key: node.id,
    title: node.title_i18n?.[locale] ?? node.title,
    children: node.children?.length
      ? roleMenuTreeData(node.children, locale)
      : undefined,
  }));
}

/** Server-managed rows are read-only: edit and delete answer 403. */
export function isSystemRole(row: Pick<AdminRoleRow, "system">): boolean {
  return row.system === true;
}

/** Stable ids of seeded deployment role templates. */
export const DEPLOYMENT_ROLE_TEMPLATE_IDS = [
  "deploy.tenant_provisioner",
  "deploy.readonly_support",
  "deploy.readonly_audit",
  "deploy.channel_ops",
] as const;

export function isDeploymentRoleTemplate(id: string): boolean {
  return (DEPLOYMENT_ROLE_TEMPLATE_IDS as readonly string[]).includes(id);
}

/**
 * Prefill values when the operator picks a seeded deployment template on create.
 * The new row stays user-authored (`system=false`); the template itself is not
 * mutated.
 */
export function applyRoleTemplate(
  template: Pick<AdminRoleRow, "name" | "data_scope" | "remark" | "menu_ids">,
): { name: string; data_scope: string; remark: string; menuIds: string[] } {
  return {
    name: template.name,
    data_scope: template.data_scope?.trim() || "all",
    remark: template.remark?.trim() || "",
    menuIds: [...(template.menu_ids ?? [])],
  };
}

/** Write readiness of a row: only built-in system rows are read-only. */
export function isRoleRowReadOnly(
  row: Pick<AdminRoleRow, "system">,
  _session: { domain?: "tenant" | "platform"; productId?: string | null },
): boolean {
  return isSystemRole(row);
}

/**
 * Scope options of the editor. `custom` needs department ids this editor does
 * not own, so it is only offered to keep an existing custom row intact (the
 * write body then carries the row's stored ids).
 */
export function dataScopeOptions(
  row: Pick<AdminRoleRow, "data_scope"> | null,
  t: RoleTranslator,
): { value: RoleDataScope; label: string }[] {
  const scopes: RoleDataScope[] = [...ROLE_DATA_SCOPES];
  if (row?.data_scope === "custom") scopes.push("custom");
  return scopes.map((scope) => ({
    value: scope,
    label: t(`roles.dataScope.${scope}`),
  }));
}

export type RoleWriteContext = {
  /** Row being edited (`null` on create). */
  row?: AdminRoleRow | null;
  /** Session identity domain (echoed for template/tree decisions). */
  domain?: "tenant" | "platform";
};

/**
 * Write body of the editor. Status / sort are preserved from the edited row
 * (the form does not expose them, and omitting them would reset a disabled
 * role to active). `dept_ids` survive a custom scope. No product binding is
 * written.
 */
export function roleWriteBody(
  values: { name: string; data_scope: string; remark?: string | null },
  menuIds: readonly string[],
  context: RoleWriteContext = {},
): AdminRoleWrite {
  const row = context.row ?? null;
  const body: AdminRoleWrite = {
    name: values.name.trim(),
    data_scope: values.data_scope,
    remark: values.remark?.trim() || null,
    menu_ids: [...menuIds],
    status: row?.status ?? "active",
    sort: row?.sort ?? 0,
  };
  if (values.data_scope === "custom") {
    body.dept_ids = [...(row?.dept_ids ?? [])];
  }
  return body;
}
