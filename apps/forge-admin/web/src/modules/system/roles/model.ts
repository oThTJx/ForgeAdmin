/**
 * Pure helpers behind the role page: which menu nodes a fresh role starts
 * with, how a row's product reads, and the write body the editor submits.
 *
 * A role belongs to one product. The server owns that column: a tenant role
 * takes the session product, a deployment role takes the payload on create and
 * keeps its stored provenance on edit. The page therefore only *echoes* the
 * provenance it was shown — it never lets an operator re-bind a role.
 *
 * A `system` row is derived from a product definition (the next product save
 * recomputes it), so the page treats the whole row as read-only. A deployment
 * console also lists roles of *other* products whose grant tree the session
 * does not carry: those rows stay read-only until the operator switches product.
 */

import type { TreeDataNode } from "antd";
import type { AdminRoleRow, AdminRoleWrite } from "@/core/http/admin-api";
import type { MenuNode } from "@/core/menu/model";
import type { ProductOption } from "@/core/platform/types";

/** One-argument translator: the locale dictionaries own every user-facing key. */
export type RoleTranslator = (key: string) => string;

/** Menu title source (`/admin/products/mine` cards carry the same titles). */
export type RoleProductSource = Pick<ProductOption, "id" | "title" | "title_i18n">;

/** Scopes the editor offers without a department picker. */
export const ROLE_DATA_SCOPES = ["all", "dept_and_sub", "dept", "self"] as const;

export type RoleDataScope = (typeof ROLE_DATA_SCOPES)[number] | "custom";

function productTitle(
  id: string,
  products: readonly RoleProductSource[],
  locale: string,
): string | undefined {
  const product = products.find((item) => item.id === id);
  if (!product) return undefined;
  return product.title_i18n?.[locale] ?? product.title ?? id;
}

/**
 * Product cell: a system row follows its product by definition, so it reads as
 * the localized "follows product" instead of a product name. An operator row
 * resolves the title of the product it carries; an unknown product (not in the
 * session's product list) stays its id, and a row without one reads "-".
 */
export function roleProductLabel(
  row: Pick<AdminRoleRow, "system" | "product_id">,
  products: readonly RoleProductSource[],
  locale: string,
  t: RoleTranslator,
): string {
  if (row.system) return t("roles.followProduct");
  const id = row.product_id?.trim();
  if (!id) return "-";
  return productTitle(id, products, locale) ?? id;
}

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

/** Product-derived rows are read-only: edit and delete answer 403. */
export function isSystemRole(row: Pick<AdminRoleRow, "system">): boolean {
  return row.system === true;
}

/**
 * Whether a row belongs to a product other than the session product.
 *
 * A deployment-console session lists the roles of every product, while the
 * editor's grant tree is the ceiling of the session product only. Writing a
 * foreign row from there would silently rewrite its `menu_ids` against the
 * wrong tree (or fail server-side), so the page keeps such rows read-only and
 * asks the operator to switch product first. Tenant sessions are bound to the
 * session product by the server, so they never see a foreign row.
 */
export function isForeignProductRole(
  row: Pick<AdminRoleRow, "product_id">,
  domain: "tenant" | "platform" | undefined,
  sessionProductId: string | null | undefined,
): boolean {
  if (domain !== "platform") return false;
  return (row.product_id?.trim() ?? "") !== (sessionProductId?.trim() ?? "");
}

/** Write readiness of a row: system rows and foreign rows accept no write. */
export function isRoleRowReadOnly(
  row: Pick<AdminRoleRow, "system" | "product_id">,
  session: { domain?: "tenant" | "platform"; productId?: string | null },
): boolean {
  if (isSystemRole(row)) return true;
  return isForeignProductRole(row, session.domain, session.productId);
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
  /** Session identity domain: only the deployment console names the product. */
  domain?: "tenant" | "platform";
  /** Session product, the only product a deployment create can bind. */
  sessionProductId?: string | null;
};

/**
 * Write body of the editor. Status / sort are preserved from the edited row
 * (the form does not expose them, and omitting them would reset a disabled
 * role to active). `dept_ids` survive a custom scope. `product_id` is echoed
 * unchanged for the deployment domain — a tenant write takes the session
 * product server-side, and an edit never re-binds a role either way.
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
  if (context.domain === "platform") {
    const product = row?.product_id?.trim() || context.sessionProductId?.trim();
    if (product) body.product_id = product;
  }
  return body;
}
