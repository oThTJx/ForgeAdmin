import { resolveI18n } from "@/core/platform/i18n";
import type { Locale } from "@/core/platform/types";
import type { MenuNode } from "@/core/menu/model";

export type { MenuNode } from "@/core/menu/model";

export type MenuItem = {
  path: string;
  title: string;
  titleI18n?: Record<string, string> | null;
  componentKey?: string;
  icon?: string | null;
  parentPath?: string;
  sort: number;
  permission?: string | null;
  menuType: MenuNode["menu_type"];
  visible?: boolean;
  iframe?: boolean;
  linkUrl?: string | null;
  keepAlive?: boolean;
  fixedTab?: boolean;
  hideTab?: boolean;
  badgeDot?: boolean;
  badgeText?: string | null;
  activePath?: string | null;
  redirect?: string | null;
  queryParams?: Record<string, string> | null;
};

export type NavNode = {
  key: string;
  path?: string;
  title: string;
  icon?: string | null;
  children?: NavNode[];
  permission?: string | null;
  activePath?: string | null;
  appKey?: string;
  external?: boolean;
  iframe?: boolean;
  badgeDot?: boolean;
  badgeText?: string | null;
};

export function normalizePath(path: string): string {
  return path.startsWith("/") ? path : `/${path}`;
}

export function appendQuery(
  base: string,
  query?: Record<string, string> | null,
): string {
  if (!query || Object.keys(query).length === 0) return base;
  const url = new URL(base, "http://forge.local");
  for (const [key, value] of Object.entries(query)) {
    url.searchParams.set(key, value);
  }
  if (/^https?:\/\//i.test(base)) {
    return url.toString();
  }
  const q = url.searchParams.toString();
  return `${url.pathname}${q ? `?${q}` : ""}${url.hash}`;
}

/**
 * Menu forest of the session.
 *
 * `purpose: "role"` asks for the **role editor** reply: every node type inside
 * the product ceiling (buttons included) that the session may grant. Navigation
 * is the default and stays button-free.
 */
export function fetchMenuTree(
  client: { get: <T>(path: string) => Promise<T> },
  purpose?: "role",
): Promise<MenuNode[]> {
  const path = purpose
    ? `/admin/menus/tree?purpose=${purpose}`
    : "/admin/menus/tree";
  return client
    .get<{ data: MenuNode[] }>(path)
    .then((body) => body.data ?? []);
}

function isRoutableLeaf(node: MenuNode): boolean {
  if (node.menu_type === "menu") {
    return Boolean(node.path && (node.component_key || node.redirect));
  }
  if (node.menu_type === "link") {
    return Boolean(node.link_url) || (Boolean(node.iframe) && Boolean(node.path));
  }
  return false;
}

function toMenuItem(
  node: MenuNode,
  locale: Locale,
  parentPath?: string,
): MenuItem | null {
  if (!isRoutableLeaf(node)) return null;
  const path =
    node.menu_type === "link" && node.iframe && node.path
      ? normalizePath(node.path)
      : node.path
        ? normalizePath(node.path)
        : node.link_url ?? "";
  if (!path) return null;
  return {
    path: appendQuery(path, node.query_params),
    title: resolveI18n(node.title_i18n, node.title, locale),
    titleI18n: node.title_i18n ?? undefined,
    componentKey: node.component_key ?? undefined,
    icon: node.icon,
    parentPath,
    sort: node.sort ?? 0,
    permission: node.permission,
    menuType: node.menu_type,
    visible: node.visible !== false,
    iframe: Boolean(node.iframe),
    linkUrl: node.link_url,
    keepAlive: node.keep_alive !== false,
    fixedTab: Boolean(node.fixed_tab),
    hideTab: Boolean(node.hide_tab),
    badgeDot: Boolean(node.badge_dot),
    badgeText: node.badge_text,
    activePath: node.active_path,
    redirect: node.redirect,
    queryParams: node.query_params,
  };
}

/**
 * Flatten routable leaves (menu + iframe links). Includes `visible=false`.
 * `isKnown` drops unknown component keys for menu pages.
 */
export function flattenMenus(
  nodes: MenuNode[],
  options: {
    locale: Locale;
    isKnown?: (componentKey: string) => boolean;
    out?: MenuItem[];
    parentPath?: string;
  },
): MenuItem[] {
  const out = options.out ?? [];
  for (const node of nodes) {
    if (node.enabled === false) {
      continue;
    }
    const item = toMenuItem(node, options.locale, options.parentPath);
    if (item) {
      if (
        node.menu_type === "menu" &&
        options.isKnown &&
        item.componentKey &&
        !options.isKnown(item.componentKey)
      ) {
        // skip unknown page
      } else {
        out.push(item);
      }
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

export type NavBadge = {
  badgeDot?: boolean;
  badgeText?: string | null;
};

export type ToNavTreeOptions = {
  isKnown?: (componentKey: string) => boolean;
  /** Optional live badge overlay (e.g. unread). Pure: does not fetch. */
  badgeOf?: (node: MenuNode) => NavBadge | null | undefined;
  /** Group menu roots under their owning application (multi-app products). */
  groupApps?: boolean;
  appTitleOf?: (appKey: string) => string;
};

function applyBadge(node: MenuNode, base: NavBadge, badgeOf?: ToNavTreeOptions["badgeOf"]): NavBadge {
  const overlay = badgeOf?.(node);
  if (!overlay) return base;
  return {
    badgeDot: overlay.badgeDot ?? base.badgeDot,
    badgeText: overlay.badgeText !== undefined ? overlay.badgeText : base.badgeText,
  };
}

/** Sidebar / command palette tree — drops invisible nodes; may promote single children. */
export function toNavTree(
  nodes: MenuNode[],
  locale: Locale,
  isKnownOrOptions?: ((componentKey: string) => boolean) | ToNavTreeOptions,
): NavNode[] {
  const options: ToNavTreeOptions =
    typeof isKnownOrOptions === "function"
      ? { isKnown: isKnownOrOptions }
      : (isKnownOrOptions ?? {});
  const { isKnown, badgeOf } = options;
  const out: NavNode[] = [];
  for (const node of nodes) {
    if (node.enabled === false || node.visible === false) continue;

    if (node.menu_type === "link") {
      if (node.iframe && node.path) {
        const badge = applyBadge(
          node,
          { badgeDot: Boolean(node.badge_dot), badgeText: node.badge_text },
          badgeOf,
        );
        out.push({
          key: normalizePath(node.path),
          path: appendQuery(normalizePath(node.path), node.query_params),
          title: resolveI18n(node.title_i18n, node.title, locale),
          icon: node.icon,
          permission: node.permission,
          appKey: node.app_key ?? undefined,
          activePath: node.active_path,
          iframe: true,
          ...badge,
        });
      } else if (node.link_url) {
        const badge = applyBadge(
          node,
          { badgeDot: Boolean(node.badge_dot), badgeText: node.badge_text },
          badgeOf,
        );
        out.push({
          key: `link:${node.id}`,
          path: appendQuery(node.link_url, node.query_params),
          title: resolveI18n(node.title_i18n, node.title, locale),
          icon: node.icon,
          permission: node.permission,
          appKey: node.app_key ?? undefined,
          external: true,
          ...badge,
        });
      }
      continue;
    }

    if (node.menu_type === "menu") {
      if (!node.path || (!node.component_key && !node.redirect)) continue;
      if (node.component_key && isKnown && !isKnown(node.component_key)) {
        continue;
      }
      const badge = applyBadge(
        node,
        { badgeDot: Boolean(node.badge_dot), badgeText: node.badge_text },
        badgeOf,
      );
      out.push({
        key: normalizePath(node.path),
        path: appendQuery(normalizePath(node.path), node.query_params),
        title: resolveI18n(node.title_i18n, node.title, locale),
        icon: node.icon,
        permission: node.permission,
        appKey: node.app_key ?? undefined,
        activePath: node.active_path,
        ...badge,
      });
      continue;
    }

    // dir
    const children = node.children?.length
      ? toNavTree(node.children, locale, options)
      : [];
    if (!children.length) continue;
    if (node.always_show === false && children.length === 1) {
      out.push(children[0]!);
      continue;
    }
    const badge = applyBadge(
      node,
      { badgeDot: Boolean(node.badge_dot), badgeText: node.badge_text },
      badgeOf,
    );
    out.push({
      key: `dir:${node.id}`,
      appKey: node.app_key ?? undefined,
      title: resolveI18n(node.title_i18n, node.title, locale),
      icon: node.icon ?? children[0]?.icon,
      children,
      permission: node.permission,
      ...badge,
    });
  }
  if (options.groupApps) {
    const groups = new Map<string, NavNode[]>();
    const rest: NavNode[] = [];
    for (const node of out) {
      if (!node.appKey) {
        rest.push(node);
        continue;
      }
      groups.set(node.appKey, [...(groups.get(node.appKey) ?? []), node]);
    }
    if (groups.size > 1) {
      return [
        ...rest,
        ...Array.from(groups.entries()).map(([appKey, children]) => ({
          key: `app:${appKey}`,
          title: options.appTitleOf?.(appKey) ?? appKey,
          children,
        })),
      ];
    }
  }
  return out;
}

export function findHomePath(
  tree: MenuNode[],
  locale: Locale,
  isKnown?: (key: string) => boolean,
): string {
  const flat = flattenMenus(tree, { locale, isKnown }).filter((item) => {
    const node = findNodeByPath(tree, item.path.split("?")[0]!);
    return node?.visible !== false && item.menuType === "menu";
  });
  const dashboard = flat.find((item) => item.componentKey === "dashboard");
  return dashboard?.path ?? flat[0]?.path ?? "/dashboard";
}

export function findMenuItem(
  tree: MenuNode[],
  path: string,
  locale: Locale,
): MenuItem | undefined {
  const target = normalizePath(path.split("?")[0] || path);
  return flattenMenus(tree, { locale }).find(
    (item) => normalizePath(item.path.split("?")[0] || item.path) === target,
  );
}

function findNodeByPath(nodes: MenuNode[], path: string): MenuNode | null {
  const target = normalizePath(path);
  for (const node of nodes) {
    if (node.path && normalizePath(node.path) === target) return node;
    if (node.children?.length) {
      const found = findNodeByPath(node.children, target);
      if (found) return found;
    }
  }
  return null;
}

/** Breadcrumb trail for menu pages and iframe links. */
export function menuTrail(
  nodes: MenuNode[],
  path: string,
  locale: Locale,
): string[] {
  const target = normalizePath(path.replace(/\/$/, "") || "/");
  function walk(list: MenuNode[], trail: string[]): string[] | null {
    for (const node of list) {
      const title = resolveI18n(node.title_i18n, node.title, locale);
      const next = [...trail, title];
      const nodePath = node.path ? normalizePath(node.path) : null;
      if (
        (node.menu_type === "menu" || (node.menu_type === "link" && node.iframe)) &&
        nodePath === target
      ) {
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
