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
  node: Pick<MenuNode, "component_key" | "path" | "title" | "permission">,
): string {
  const k = `${node.component_key ?? ""} ${node.path ?? ""} ${node.permission ?? ""} ${node.title ?? ""}`.toLowerCase();
  if (k.includes("dashboard")) return "dashboard";
  if (k.includes("crm")) return "crm";
  if (k.includes("order")) return "orders";
  if (k.includes("role")) return "roles";
  if (k.includes("menu")) return "menus";
  if (k.includes("dept")) return "depts";
  if (k.includes("dict")) return "dicts";
  if (k.includes("param")) return "params";
  if (k.includes("session")) return "sessions";
  if (k.includes("login")) return "login-logs";
  if (k.includes("audit")) return "audit";
  if (k.includes("server") || k.includes("monitor")) return "monitor";
  if (k.includes("job")) return "jobs";
  if (k.includes("file") || k.includes("storage")) return "files";
  if (k.includes("user")) return "users";
  if (k.includes("profile")) return "profile";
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
        sort: node.sort ?? 0,
        permission: node.permission,
      });
    }
    if (node.children?.length) flattenMenus(node.children, { ...options, out });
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
    out.push({
      key: `dir:${node.id}`,
      title: resolveI18n(node.title_i18n, node.title, locale),
      iconKey: children[0]?.iconKey ?? "folder",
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
