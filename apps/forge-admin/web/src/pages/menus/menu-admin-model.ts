import {
  buildMenuTree,
  collectDescendantIds,
  type MenuNode,
  type MenuTreeNode,
  type MenuType,
  type MenuWrite,
} from "@/admin/menu/model";
import type { Locale } from "@/admin/shell/types";
import type { DataNode } from "antd/es/tree";

export const MENUS_KEY = ["admin", "menus"] as const;

export type MenuFieldCode =
  | "menu.type.invalid"
  | "menu.title.required"
  | "menu.title.too_long"
  | "menu.sort.invalid"
  | "menu.dir.invalid_field"
  | "menu.menu.required_path"
  | "menu.menu.target_required"
  | "menu.menu.invalid_field"
  | "menu.link.invalid_url"
  | "menu.link.path_required"
  | "menu.link.invalid_field"
  | "menu.tab.conflict"
  | "menu.query.invalid"
  | "menu.text.too_long"
  | "menu.parent.not_directory"
  | "menu.parent.cycle";

export type MenuDraft = Omit<MenuWrite, "query_params" | "title_i18n" | "sort"> & {
  id?: string;
  sort: number;
  title_i18n_en?: string;
  query_params: Array<{ key: string; value: string }>;
};

export function emptyDraft(parentId?: string | null): MenuDraft {
  return {
    parent_id: parentId ?? null,
    title: "",
    title_i18n_en: "",
    menu_type: "menu",
    path: null,
    component_key: null,
    permission: null,
    icon: null,
    redirect: null,
    active_path: null,
    link_url: null,
    iframe: false,
    enabled: true,
    visible: true,
    keep_alive: true,
    fixed_tab: false,
    hide_tab: false,
    always_show: true,
    badge_dot: false,
    badge_text: null,
    description: null,
    sort: 0,
    query_params: [],
  };
}

export function menuNodeToWrite(node: MenuNode): MenuWrite {
  return {
    parent_id: node.parent_id ?? null,
    title: node.title,
    title_i18n: { ...(node.title_i18n ?? {}) },
    menu_type: node.menu_type,
    path: node.path ?? null,
    component_key: node.component_key ?? null,
    permission: node.permission ?? null,
    icon: node.icon ?? null,
    redirect: node.redirect ?? null,
    active_path: node.active_path ?? null,
    link_url: node.link_url ?? null,
    iframe: Boolean(node.iframe),
    enabled: node.enabled !== false,
    visible: node.visible !== false,
    keep_alive: node.keep_alive !== false,
    fixed_tab: Boolean(node.fixed_tab),
    hide_tab: Boolean(node.hide_tab),
    always_show: node.always_show !== false,
    badge_dot: Boolean(node.badge_dot),
    badge_text: node.badge_text ?? null,
    query_params: { ...(node.query_params ?? {}) },
    description: node.description ?? null,
    sort: node.sort ?? 0,
  };
}

export function menuNodeToDraft(node: MenuNode): MenuDraft {
  const write = menuNodeToWrite(node);
  const query = Object.entries(write.query_params ?? {}).map(([key, value]) => ({
    key,
    value,
  }));
  return {
    id: node.id,
    parent_id: write.parent_id,
    title: write.title,
    title_i18n_en: write.title_i18n?.["en-US"] ?? "",
    menu_type: write.menu_type,
    path: write.path,
    component_key: write.component_key,
    permission: write.permission,
    icon: write.icon,
    redirect: write.redirect,
    active_path: write.active_path,
    link_url: write.link_url,
    iframe: write.iframe,
    enabled: write.enabled,
    visible: write.visible,
    keep_alive: write.keep_alive,
    fixed_tab: write.fixed_tab,
    hide_tab: write.hide_tab,
    always_show: write.always_show,
    badge_dot: write.badge_dot,
    badge_text: write.badge_text,
    description: write.description,
    sort: write.sort ?? 0,
    query_params: query,
  };
}

export function menuDraftToWrite(
  values: MenuDraft,
  previousI18n?: Record<string, string> | null,
): MenuWrite {
  const query_params: Record<string, string> = {};
  for (const row of values.query_params ?? []) {
    const key = row.key?.trim();
    if (!key) continue;
    query_params[key] = row.value ?? "";
  }
  const title_i18n = { ...(previousI18n ?? {}) };
  title_i18n["zh-CN"] = values.title;
  if (values.title_i18n_en?.trim()) {
    title_i18n["en-US"] = values.title_i18n_en.trim();
  }
  return {
    parent_id: values.parent_id ?? null,
    title: values.title,
    title_i18n,
    menu_type: values.menu_type,
    path: values.path || null,
    component_key: values.component_key || null,
    permission: values.permission || null,
    icon: values.icon || null,
    redirect: values.redirect || null,
    active_path: values.active_path || null,
    link_url: values.link_url || null,
    iframe: Boolean(values.iframe),
    enabled: values.enabled !== false,
    visible: values.visible !== false,
    keep_alive: values.keep_alive !== false,
    fixed_tab: Boolean(values.fixed_tab),
    hide_tab: Boolean(values.hide_tab),
    always_show: values.always_show !== false,
    badge_dot: Boolean(values.badge_dot),
    badge_text: values.badge_text || null,
    query_params,
    description: values.description || null,
    sort: Number(values.sort ?? 0),
  };
}

function hasValue(value: unknown): boolean {
  if (value == null) return false;
  if (typeof value === "string") return value.trim().length > 0;
  if (typeof value === "boolean") return value;
  if (Array.isArray(value)) return value.length > 0;
  if (typeof value === "object") return Object.keys(value as object).length > 0;
  return true;
}

export function validateMenuDraft(
  rowId: string | undefined,
  values: MenuDraft,
  rows: readonly MenuNode[],
): MenuFieldCode[] {
  const codes: MenuFieldCode[] = [];
  const type = values.menu_type as MenuType;
  if (type !== "dir" && type !== "menu" && type !== "link") {
    codes.push("menu.type.invalid");
  }
  if (!values.title?.trim()) codes.push("menu.title.required");
  else if (values.title.length > 64) codes.push("menu.title.too_long");
  if (Number(values.sort) < 0) codes.push("menu.sort.invalid");
  if (values.fixed_tab && values.hide_tab) codes.push("menu.tab.conflict");
  if ((values.badge_text?.length ?? 0) > 16 || (values.description?.length ?? 0) > 200) {
    codes.push("menu.text.too_long");
  }
  if ((values.query_params?.length ?? 0) > 16) codes.push("menu.query.invalid");

  if (type === "dir") {
    if (
      hasValue(values.path) ||
      hasValue(values.component_key) ||
      hasValue(values.link_url) ||
      values.iframe ||
      (values.query_params?.length ?? 0) > 0
    ) {
      codes.push("menu.dir.invalid_field");
    }
  }
  if (type === "menu") {
    if (!values.path?.trim()) codes.push("menu.menu.required_path");
    if (!values.component_key?.trim() && !values.redirect?.trim()) {
      codes.push("menu.menu.target_required");
    }
    if (hasValue(values.link_url) || values.iframe) {
      codes.push("menu.menu.invalid_field");
    }
  }
  if (type === "link") {
    if (!values.link_url?.trim()) codes.push("menu.link.invalid_url");
    else {
      try {
        const url = new URL(values.link_url);
        if (url.protocol !== "http:" && url.protocol !== "https:") {
          codes.push("menu.link.invalid_url");
        }
      } catch {
        codes.push("menu.link.invalid_url");
      }
    }
    if (values.iframe && !values.path?.trim()) codes.push("menu.link.path_required");
    if (hasValue(values.component_key) || hasValue(values.redirect)) {
      codes.push("menu.link.invalid_field");
    }
  }

  if (values.parent_id) {
    const parent = rows.find((row) => row.id === values.parent_id);
    if (!parent || parent.menu_type !== "dir") codes.push("menu.parent.not_directory");
    if (rowId) {
      const tree = buildMenuTree(rows);
      const self = findTreeNode(tree, rowId);
      if (self) {
        const banned = new Set([rowId, ...collectDescendantIds(self)]);
        if (banned.has(values.parent_id)) codes.push("menu.parent.cycle");
      }
    }
  }
  return [...new Set(codes)];
}

function findTreeNode(nodes: MenuTreeNode[], id: string): MenuTreeNode | null {
  for (const node of nodes) {
    if (node.id === id) return node;
    const found = findTreeNode(node.children, id);
    if (found) return found;
  }
  return null;
}

/** Directory options for parent select; excludes `excludeId` and its descendants. */
export function dirTreeOptions(
  rows: readonly MenuNode[],
  excludeId?: string,
): Array<{ value: string; label: string }> {
  const banned = new Set<string>();
  if (excludeId) {
    banned.add(excludeId);
    const full = buildMenuTree(rows);
    const self = findTreeNode(full, excludeId);
    if (self) for (const id of collectDescendantIds(self)) banned.add(id);
  }
  const out: Array<{ value: string; label: string }> = [];
  const walk = (nodes: MenuTreeNode[], depth: number) => {
    for (const node of nodes) {
      if (node.menu_type !== "dir" || banned.has(node.id)) continue;
      out.push({
        value: node.id,
        label: `${"— ".repeat(depth)}${node.title}`,
      });
      walk(node.children, depth + 1);
    }
  };
  walk(buildMenuTree(rows.filter((row) => row.menu_type === "dir")), 0);
  return out;
}

export function toRoleTreeData(
  nodes: readonly MenuNode[],
  locale: Locale,
): DataNode[] {
  const enabled = nodes.filter((node) => node.enabled !== false);
  const tree = buildMenuTree(enabled);
  const mapNode = (node: MenuTreeNode): DataNode => ({
    key: node.id,
    title:
      node.title_i18n?.[locale] ??
      node.title_i18n?.["zh-CN"] ??
      node.title,
    children: node.children.map(mapNode),
  });
  return tree.map(mapNode);
}

export function siblingIds(
  rows: readonly MenuNode[],
  parentId: string | null | undefined,
): string[] {
  return rows
    .filter((row) => (row.parent_id ?? null) === (parentId ?? null))
    .sort((a, b) => a.sort - b.sort || a.id.localeCompare(b.id))
    .map((row) => row.id);
}
