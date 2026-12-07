import {
  fetchMenuTree,
  flattenMenus as flattenMenusBase,
  normalizePath,
} from "../menu/tree";
import type { Locale, MenuItem, MenuNode } from "./types";
import { resolveI18n } from "./i18n";

export type { MenuItem, MenuNode };
export { fetchMenuTree };

export type NavNode = {
  key: string;
  path?: string;
  title: string;
  iconKey: string;
  children?: NavNode[];
  permission?: string | null;
};

/** Semantic icon keys; each shell maps them to its own icon set. */
export function iconKeyFor(
  node: Pick<MenuNode, "id" | "component_key" | "path" | "title" | "permission">,
): string {
  const id = (node.id ?? "").toLowerCase();
  const key = (node.component_key ?? "").toLowerCase();
  const path = (node.path ?? "").toLowerCase();
  const perm = (node.permission ?? "").toLowerCase();
  const title = (node.title ?? "").toLowerCase();
  const blob = `${id} ${key} ${path} ${perm} ${title}`;

  if (id === "ops" || key.startsWith("ops.") || path.startsWith("/ops")) {
    if (blob.includes("messaging") || blob.includes("inbox") || blob.includes("campaign")) {
      return "messaging";
    }
    if (blob.includes("job") || blob.includes("task")) return "jobs";
    if (blob.includes("file") || blob.includes("storage")) return "files";
    return "ops";
  }
  if (blob.includes("dashboard")) return "dashboard";
  if (blob.includes("business") || blob.includes("业务运营")) return "business";
  if (blob.includes("crm") || blob.includes("customer") || blob.includes("contact")) return "crm";
  if (blob.includes("order") || blob.includes("mall")) return "orders";
  if (blob.includes("member")) return "members";
  if (blob.includes("assistant") || blob.includes("ai.") || blob.includes("/ai/")) return "ai";
  if (blob.includes("provider") || blob.includes("routing") || blob.includes("model")) return "ai";
  if (blob.includes("mail") || blob.includes("sms") || blob.includes("payment") || blob.includes("channel") || blob.includes("infra")) {
    return "infra";
  }
  if (blob.includes("role")) return "roles";
  if (blob.includes("menu")) return "menus";
  if (blob.includes("dept")) return "depts";
  if (blob.includes("dict")) return "dicts";
  if (blob.includes("param")) return "params";
  if (blob.includes("session")) return "sessions";
  if (blob.includes("login")) return "login-logs";
  if (blob.includes("audit")) return "audit";
  if (blob.includes("server") || blob.includes("monitor")) return "monitor";
  if (blob.includes("job") || blob.includes("task")) return "jobs";
  if (blob.includes("file") || blob.includes("storage")) return "files";
  if (blob.includes("messaging") || blob.includes("inbox") || blob.includes("campaign")) {
    return "messaging";
  }
  if (blob.includes("user")) return "users";
  if (blob.includes("profile")) return "profile";
  if (blob.includes("system")) return "system";
  return "folder";
}

/**
 * Flatten leaf menus into navigable pages. Locale-aware titles via `title_i18n`.
 * `isKnown` filters `component_key`s the current shell cannot render.
 */
export function flattenMenus(
  nodes: MenuNode[],
  options: {
    locale: Locale;
    isKnown?: (componentKey: string) => boolean;
    out?: MenuItem[];
    parentPath?: string;
  } = { locale: "zh-CN" },
): MenuItem[] {
  const out = options.out ?? [];
  for (const node of nodes) {
    if (
      node.menu_type === "menu" &&
      node.path &&
      node.component_key &&
      (!options.isKnown || options.isKnown(node.component_key))
    ) {
      out.push({
        path: normalizePath(node.path),
        title: resolveI18n(node.title_i18n, node.title, options.locale),
        titleI18n: node.title_i18n ?? undefined,
        componentKey: node.component_key,
        iconKey: iconKeyFor(node),
        parentPath: options.parentPath,
        sort: node.sort ?? 0,
        permission: node.permission,
      });
    }
    if (node.children?.length) {
      flattenMenus(node.children, {
        ...options,
        out,
        parentPath: node.path ? normalizePath(node.path) : options.parentPath,
      });
    }
  }
  return out;
}

/** Non-locale flatten kept for callers that only need paths/keys. */
export function flattenMenusRaw(
  nodes: MenuNode[],
  options: {
    isKnown?: (componentKey: string) => boolean;
    out?: MenuItem[];
  } = {},
): MenuItem[] {
  return flattenMenusBase(nodes, options);
}

/** Pages reachable by route or global actions but omitted from the sider. */
const SIDEBAR_HIDDEN_KEYS = new Set(["profile", "ops.assistant"]);

/** Navigation tree for shells (drops buttons and hidden nodes, keeps dirs). */
export function toNavTree(
  nodes: MenuNode[],
  locale: Locale,
  isKnown?: (componentKey: string) => boolean,
): NavNode[] {
  const out: NavNode[] = [];
  for (const node of nodes) {
    if (node.menu_type === "button" || node.visible === false) continue;
    const children = node.children?.length ? toNavTree(node.children, locale, isKnown) : [];
    if (node.menu_type === "menu") {
      if (!node.path || !node.component_key) continue;
      if (SIDEBAR_HIDDEN_KEYS.has(node.component_key)) continue;
      if (isKnown && !isKnown(node.component_key)) continue;
      out.push({
        key: node.path,
        path: normalizePath(node.path),
        title: resolveI18n(node.title_i18n, node.title, locale),
        iconKey: iconKeyFor(node),
        permission: node.permission,
      });
      continue;
    }
    if (!children.length) continue;
    const dirIcon = iconKeyFor(node);
    out.push({
      key: `dir:${node.id}`,
      title: resolveI18n(node.title_i18n, node.title, locale),
      iconKey: dirIcon !== "folder" ? dirIcon : (children[0]?.iconKey ?? "folder"),
      children,
      permission: node.permission,
    });
  }
  return out;
}

export function findHomePath(
  tree: MenuNode[],
  locale: Locale,
  isKnown?: (key: string) => boolean,
): string {
  const flat = flattenMenus(tree, { locale, isKnown });
  const dashboard = flat.find((item) => item.componentKey === "dashboard");
  return dashboard?.path ?? flat[0]?.path ?? "/dashboard";
}

export function findMenuItem(
  tree: MenuNode[],
  path: string,
  locale: Locale,
): MenuItem | undefined {
  return flattenMenus(tree, { locale }).find((item) => item.path === path);
}

/** Breadcrumb trail for a path. */
export function menuTrail(nodes: MenuNode[], path: string, locale: Locale): string[] {
  const target = path.replace(/\/$/, "") || "/";
  function walk(list: MenuNode[], trail: string[]): string[] | null {
    for (const node of list) {
      const title = resolveI18n(node.title_i18n, node.title, locale);
      const next = [...trail, title];
      if (node.menu_type === "menu" && node.path && normalizePath(node.path) === target) {
        return next;
      }
      if (node.children?.length) {
        const found = walk(node.children, next);
        if (found) return found;
      }
    }
    return null;
  }
  return walk(nodes, []) ?? [];
}
