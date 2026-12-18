import {
  buildMenuTree,
  collectDescendantIds,
  type MenuNode,
  type MenuTreeNode,
  type MenuType,
  type MenuWrite,
} from "@/core/menu/model";
import type { Locale } from "@/core/platform/types";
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
  | "menu.button.parent_required"
  | "menu.button.parent_invalid"
  | "menu.button.permission_required"
  | "menu.button.route_forbidden"
  | "menu.parent.not_directory"
  | "menu.parent.cycle"
  | "menu.parent.not_found"
  | "menu.parent.app_key_retired"
  | "menu.app.domain"
  | "menu.app.unresolved";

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
    surface: "control",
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
    surface: node.surface ?? "control",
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
    surface: write.surface,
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
  } else {
    delete title_i18n["en-US"];
  }
  if (values.menu_type === "button") {
    // Buttons are grant targets only. Normalize here so the payload and the
    // draft validation agree with the server's `MenuWrite::into_record`.
    return {
      parent_id: values.parent_id ?? null,
      title: values.title,
      title_i18n,
      menu_type: "button",
      path: null,
      component_key: null,
      permission: values.permission || null,
      icon: null,
      redirect: null,
      active_path: null,
      link_url: null,
      iframe: false,
      enabled: values.enabled !== false,
      visible: false,
      keep_alive: false,
      fixed_tab: false,
      hide_tab: false,
      always_show: false,
      badge_dot: false,
      badge_text: null,
      query_params: {},
      description: values.description || null,
      sort: Number(values.sort ?? 0),
      surface: values.surface,
    };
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
    surface: values.surface,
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

function validQueryKey(key: string): boolean {
  return /^[A-Za-z_][A-Za-z0-9_.-]*$/.test(key);
}

export function validateMenuDraft(
  rowId: string | undefined,
  values: MenuDraft,
  rows: readonly MenuNode[],
): MenuFieldCode[] {
  const codes: MenuFieldCode[] = [];
  const type = values.menu_type as MenuType;
  if (type !== "dir" && type !== "menu" && type !== "link" && type !== "button") {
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
  const queryKeys = (values.query_params ?? [])
    .map((row) => row.key?.trim())
    .filter((key): key is string => Boolean(key));
  if (
    queryKeys.some((key) => !validQueryKey(key)) ||
    new Set(queryKeys).size !== queryKeys.length ||
    (values.query_params ?? []).some((row) => (row.value?.length ?? 0) > 256)
  ) {
    codes.push("menu.query.invalid");
  }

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
  if (type === "button") {
    // Judge the payload the drawer would actually send (normalized), not the
    // draft: the display fields are unmounted for buttons and would otherwise
    // report `undefined` as a violation.
    const body = menuDraftToWrite(values);
    if (!body.permission?.trim()) codes.push("menu.button.permission_required");
    if (
      hasValue(body.path) ||
      hasValue(body.component_key) ||
      hasValue(body.redirect) ||
      hasValue(body.link_url) ||
      hasValue(body.active_path) ||
      body.iframe ||
      body.visible ||
      body.keep_alive ||
      body.fixed_tab ||
      body.hide_tab ||
      body.badge_dot ||
      hasValue(body.badge_text) ||
      Object.keys(body.query_params ?? {}).length > 0
    ) {
      codes.push("menu.button.route_forbidden");
    }
  }

  if (type === "button" && !values.parent_id) {
    codes.push("menu.button.parent_required");
  } else if (values.parent_id) {
    const parent = rows.find((row) => row.id === values.parent_id);
    if (type === "button") {
      if (!parent || (parent.menu_type !== "dir" && parent.menu_type !== "menu")) {
        codes.push("menu.button.parent_invalid");
      }
    } else if (!parent || parent.menu_type !== "dir") {
      codes.push("menu.parent.not_directory");
    }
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
  /** Buttons may hang on a `menu` node too; every other type needs a `dir`. */
  acceptMenuParent = false,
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
      const parentable =
        node.menu_type === "dir" || (acceptMenuParent && node.menu_type === "menu");
      if (!parentable || banned.has(node.id)) continue;
      out.push({
        value: node.id,
        label: `${"— ".repeat(depth)}${node.title}`,
      });
      walk(node.children, depth + 1);
    }
  };
  walk(
    buildMenuTree(
      rows.filter(
        (row) => row.menu_type === "dir" || (acceptMenuParent && row.menu_type === "menu"),
      ),
    ),
    0,
  );
  return out;
}

export function toRoleTreeData(
  nodes: readonly MenuNode[],
  locale: Locale,
): DataNode[] {
  const byId = new Map(nodes.map((node) => [node.id, node]));
  const enabled = nodes.filter((node) => {
    if (node.enabled === false) return false;
    const seen = new Set<string>();
    let parentId = node.parent_id ?? null;
    while (parentId) {
      if (seen.has(parentId)) return false;
      seen.add(parentId);
      const parent = byId.get(parentId);
      if (!parent || parent.enabled === false || parent.menu_type !== "dir") {
        return false;
      }
      parentId = parent.parent_id ?? null;
    }
    return true;
  });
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

function menuNodeMatchesQuery(node: MenuTreeNode, query: string): boolean {
  const i18nTitles = Object.values(node.title_i18n ?? {}).filter(
    (part): part is string => Boolean(part && String(part).trim()),
  );
  const haystack = [
    node.title,
    ...i18nTitles,
    node.path,
    node.component_key,
    node.permission,
    node.link_url,
    node.redirect,
    node.active_path,
  ]
    .filter((part): part is string => Boolean(part && String(part).trim()))
    .join("\n")
    .toLowerCase();
  return haystack.includes(query);
}

export type FilteredMenuTree = {
  tree: MenuTreeNode[];
  /** Ancestor ids that should stay expanded so matches remain visible. */
  expandKeys: string[];
};

/** Filter a menu forest by keyword; keep ancestors of matches and return expand keys. */
export function filterMenuTree(
  tree: readonly MenuTreeNode[],
  query: string,
): FilteredMenuTree {
  const q = query.trim().toLowerCase();
  if (!q) {
    return { tree: tree as MenuTreeNode[], expandKeys: [] };
  }
  const expandKeys: string[] = [];
  const walk = (nodes: readonly MenuTreeNode[]): MenuTreeNode[] => {
    const out: MenuTreeNode[] = [];
    for (const node of nodes) {
      const children = walk(node.children);
      if (menuNodeMatchesQuery(node, q) || children.length > 0) {
        if (children.length > 0) expandKeys.push(node.id);
        out.push({ ...node, children });
      }
    }
    return out;
  };
  return { tree: walk(tree), expandKeys };
}

/** Map validation codes onto draft fields for Ant Form error placement. */
export function menuFieldForCode(
  code: MenuFieldCode,
): keyof MenuDraft | "title" {
  switch (code) {
    case "menu.type.invalid":
    case "menu.dir.invalid_field":
      return "menu_type";
    case "menu.button.parent_required":
    case "menu.button.parent_invalid":
      return "parent_id";
    case "menu.button.permission_required":
      return "permission";
    case "menu.button.route_forbidden":
      return "path";
    case "menu.title.required":
    case "menu.title.too_long":
      return "title";
    case "menu.sort.invalid":
      return "sort";
    case "menu.menu.required_path":
    case "menu.link.path_required":
      return "path";
    case "menu.menu.target_required":
      return "component_key";
    case "menu.menu.invalid_field":
      // link_url control is unmounted for menu type — surface on path instead
      return "path";
    case "menu.link.invalid_url":
      return "link_url";
    case "menu.link.invalid_field":
      return "component_key";
    case "menu.tab.conflict":
      return "fixed_tab";
    case "menu.query.invalid":
      return "query_params";
    case "menu.text.too_long":
      return "description";
    case "menu.parent.not_directory":
    case "menu.parent.cycle":
    case "menu.parent.not_found":
    case "menu.parent.app_key_retired":
    case "menu.app.domain":
    case "menu.app.unresolved":
      return "parent_id";
    default:
      return "title";
  }
}
