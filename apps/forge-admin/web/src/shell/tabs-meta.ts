import type { MenuItem } from "@/admin/menu/runtime";

export type AppTab = {
  path: string;
  title: string;
  title_i18n?: Record<string, string> | null;
  component_key: string;
  icon?: string | null;
  closable: boolean;
  hidden: boolean;
  fixed: boolean;
  keepAlive: boolean;
  iframe: boolean;
  linkUrl?: string | null;
  badgeDot: boolean;
  badgeText?: string | null;
  activePath?: string | null;
};

const IFRAME_COMPONENT_KEY = "__iframe__";

export function resolveTabMeta(item: MenuItem, homePath: string): AppTab | null {
  const isIframe = Boolean(item.iframe);
  const componentKey = isIframe
    ? IFRAME_COMPONENT_KEY
    : item.componentKey;
  if (!componentKey) return null;

  const fixed = Boolean(item.fixedTab);
  return {
    path: item.path,
    title: item.title,
    title_i18n: item.titleI18n,
    component_key: componentKey,
    icon: item.icon ?? null,
    closable: !fixed && item.path !== homePath,
    hidden: Boolean(item.hideTab),
    fixed,
    keepAlive: item.keepAlive !== false,
    iframe: isIframe,
    linkUrl: item.linkUrl,
    badgeDot: Boolean(item.badgeDot),
    badgeText: item.badgeText,
    activePath: item.activePath,
  };
}

export function fixedTabsFromFlat(
  flat: readonly MenuItem[],
  homePath: string,
): AppTab[] {
  return flat
    .filter((item) => item.fixedTab)
    .map((item) => resolveTabMeta(item, homePath))
    .filter((tab): tab is AppTab => tab !== null);
}

/** Refresh titles / flags on open tabs from the latest flat menu. */
export function syncTabsMeta(
  tabs: readonly AppTab[],
  flat: readonly MenuItem[],
  homePath: string,
): AppTab[] {
  const byPath = new Map(flat.map((item) => [item.path, item]));
  return tabs.map((tab) => {
    const item = byPath.get(tab.path);
    if (!item) return tab;
    return resolveTabMeta(item, homePath) ?? tab;
  });
}

export function mergeFixedTabs(
  tabs: readonly AppTab[],
  fixed: readonly AppTab[],
): AppTab[] {
  const paths = new Set(tabs.map((tab) => tab.path));
  const missing = fixed.filter((tab) => !paths.has(tab.path));
  if (!missing.length) return [...tabs];
  // Insert fixed tabs after the home (first non-closable) tab, in menu order.
  const homeIndex = tabs.findIndex((tab) => !tab.closable);
  const insertAt = homeIndex >= 0 ? homeIndex + 1 : 0;
  const next = [...tabs];
  next.splice(insertAt, 0, ...missing);
  return next;
}
