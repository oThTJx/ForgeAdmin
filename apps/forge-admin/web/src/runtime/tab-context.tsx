import { findHomePath } from "@/core/menu/runtime";
import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { useLocation, useNavigate } from "react-router";
import { useIdentity } from "@/core/auth/identity";
import { sessionScopeTenantId } from "@/core/auth/session-scope";
import { useMenus, type FlatMenu } from "@/runtime/menu-context";
import { prefetchComponent } from "@/runtime/prefetch";
import { invalidateTabQueries } from "@/runtime/query-cache";
import {
  closeTabsLeft,
  closeTabsRight,
  reorderTabList,
  retainAllowedTabs,
  tabPathAfterClose,
  withActiveTab,
} from "@/runtime/tabs-ops";
import {
  fixedTabsFromFlat,
  mergeFixedTabs,
  resolveTabMeta,
  syncTabsMeta,
  type AppTab,
} from "@/runtime/tabs-meta";
import {
  addVisit,
  evictLeastRecentTabs,
  MAX_OPEN_TABS,
  type TabVisits,
} from "@/runtime/tab-visits";

export type { AppTab };

type TabCtx = {
  tabs: AppTab[];
  remountKeys: Record<string, number>;
  openTab: (path: string) => void;
  closeTab: (path: string) => void;
  closeOthers: (path: string) => void;
  closeLeft: (path: string) => void;
  closeRight: (path: string) => void;
  closeAll: () => void;
  reorderTabs: (activePath: string, overPath: string) => void;
  refreshTab: (path?: string) => void;
};

const Ctx = createContext<TabCtx>({
  tabs: [],
  remountKeys: {},
  openTab: () => {},
  closeTab: () => {},
  closeOthers: () => {},
  closeLeft: () => {},
  closeRight: () => {},
  closeAll: () => {},
  reorderTabs: () => {},
  refreshTab: () => {},
});

/** Path-only context so the shell can ignore active-tab churn. */
export const TabActivePathContext = createContext("/dashboard");

const OPEN_TABS_KEY = "forge_open_tabs";
const MAX_RESTORED_TABS = 24;

/**
 * Open tabs are session scoped: user + tenant + product. A switch in either
 * scope dimension gets its own list instead of inheriting stale paths.
 */
function tabStorageKey(
  userId?: string,
  tenantId?: string,
  productId?: string | null,
): string {
  return `${OPEN_TABS_KEY}:${userId ?? "anon"}:${tenantId ?? "none"}:${productId ?? "none"}`;
}

function readStoredTabPaths(key: string): string[] {
  try {
    const parsed = JSON.parse(sessionStorage.getItem(key) ?? "[]") as unknown;
    if (!Array.isArray(parsed)) return [];
    return [...new Set(parsed.filter((path): path is string => typeof path === "string"))].slice(
      0,
      MAX_RESTORED_TABS,
    );
  } catch {
    return [];
  }
}

function persistTabPaths(tabs: AppTab[], key: string) {
  try {
    sessionStorage.setItem(key, JSON.stringify(tabs.map((tab) => tab.path)));
  } catch {
    /* private mode */
  }
}

function pathKey(path: string): string {
  return path.split("?")[0] || path;
}

function sameTabList(left: AppTab[], right: AppTab[]): boolean {
  if (left === right) return true;
  if (left.length !== right.length) return false;
  for (let i = 0; i < left.length; i += 1) {
    const a = left[i]!;
    const b = right[i]!;
    if (
      a.path !== b.path ||
      a.title !== b.title ||
      a.component_key !== b.component_key ||
      a.closable !== b.closable ||
      a.hidden !== b.hidden ||
      a.fixed !== b.fixed ||
      a.keepAlive !== b.keepAlive ||
      a.iframe !== b.iframe ||
      a.badgeDot !== b.badgeDot ||
      a.badgeText !== b.badgeText ||
      a.icon !== b.icon
    ) {
      return false;
    }
  }
  return true;
}

function resolveTab(path: string, flat: FlatMenu[] | null, homePath: string): AppTab | null {
  if (!flat) return null;
  const key = pathKey(path);
  const exact =
    flat.find((m) => m.path === path) ??
    flat.find((m) => pathKey(m.path) === key);
  if (!exact) return null;
  return resolveTabMeta(exact, homePath);
}

function homeTab(homePath: string, flat: FlatMenu[] | null): AppTab {
  return (
    resolveTab(homePath, flat, homePath) ?? {
      path: homePath,
      title: "工作台",
      title_i18n: { "zh-CN": "工作台", "en-US": "Dashboard" },
      component_key: "dashboard",
      closable: false,
      hidden: false,
      fixed: true,
      keepAlive: true,
      iframe: false,
      badgeDot: false,
    }
  );
}

function resolveRedirectTarget(
  path: string,
  flat: FlatMenu[] | null,
): string | null {
  if (!flat) return null;
  const key = pathKey(path);
  const item =
    flat.find((m) => m.path === path) ?? flat.find((m) => pathKey(m.path) === key);
  const target = item?.redirect?.trim();
  if (!target || target === path || target === key) return null;
  return target.startsWith("/") ? target : `/${target}`;
}

export function TabProvider({ children }: { children: ReactNode }) {
  const { flat, tree } = useMenus();
  const { data: identity } = useIdentity();
  const storageKey = tabStorageKey(
    identity?.id,
    sessionScopeTenantId(identity),
    identity?.product_id,
  );
  const storageKeyRef = useRef(storageKey);
  storageKeyRef.current = storageKey;
  const location = useLocation();
  const navigate = useNavigate();
  const [tabs, setTabs] = useState<AppTab[]>([]);
  const [remountKeys, setRemountKeys] = useState<Record<string, number>>({});
  const [activationOrder, setActivationOrder] = useState<TabVisits>(() => []);
  const activationOrderRef = useRef<TabVisits>([]);
  activationOrderRef.current = activationOrder;
  const tabsHydrated = useRef(false);
  const currentPath = useRef(location.pathname);
  currentPath.current = location.pathname;

  const capTabs = useCallback((next: AppTab[], activePath?: string) => {
    const capped = evictLeastRecentTabs(
      next,
      activationOrderRef.current,
      activePath ?? currentPath.current,
      MAX_OPEN_TABS,
    );
    return sameTabList(next, capped) ? next : capped;
  }, []);

  const homePath = useMemo(() => {
    if (tree?.length) {
      return findHomePath(tree, "zh-CN");
    }
    return flat?.find((item) => item.visible !== false)?.path || flat?.[0]?.path || "/dashboard";
  }, [flat, tree]);

  const activeTab = useMemo(
    () => resolveTab(location.pathname + location.search, flat, homePath) ??
      resolveTab(location.pathname, flat, homePath),
    [flat, homePath, location.pathname, location.search],
  );
  const renderedTabs = useMemo(
    () => withActiveTab(tabs, activeTab, homeTab(homePath, flat)),
    [activeTab, flat, homePath, tabs],
  );

  useEffect(() => {
    setActivationOrder((previous) => addVisit(previous, location.pathname));
  }, [location.pathname]);

  useEffect(() => {
    if (tabsHydrated.current || flat === null || flat.length === 0) return;
    tabsHydrated.current = true;
    const home = homeTab(homePath, flat);
    const fixed = fixedTabsFromFlat(flat, homePath).filter((tab) => tab.path !== home.path);
    const restored = readStoredTabPaths(storageKey)
      .map((path) => resolveTab(path, flat, homePath))
      .filter((tab): tab is AppTab => tab !== null && tab.path !== home.path);
    setTabs(
      capTabs(
        mergeFixedTabs([home, ...restored.slice(0, MAX_RESTORED_TABS - 1)], fixed),
        home.path,
      ),
    );
  }, [capTabs, flat, homePath, storageKey]);

  useEffect(() => {
    if (!tabsHydrated.current) return;
    persistTabPaths(tabs, storageKey);
  }, [tabs, storageKey]);

  useEffect(() => {
    if (!tabsHydrated.current || flat === null || flat.length === 0) return;
    const allowed = flat.map((item) => item.path);
    setTabs((previous) => {
      const retained = retainAllowedTabs(previous, allowed);
      const synced = syncTabsMeta(retained, flat, homePath);
      const next = capTabs(
        mergeFixedTabs(synced, fixedTabsFromFlat(flat, homePath)),
      );
      return sameTabList(previous, next) ? previous : next;
    });
  }, [capTabs, flat, homePath, storageKey]);

  useEffect(() => {
    if (flat === null || flat.length === 0) return;
    if (location.pathname === "/login") return;

    const redirectTo = resolveRedirectTarget(location.pathname, flat);
    if (redirectTo) {
      navigate(redirectTo, { replace: true });
      return;
    }

    const next =
      resolveTab(location.pathname + location.search, flat, homePath) ??
      resolveTab(location.pathname, flat, homePath);
    if (!next) {
      if (location.pathname !== pathKey(homePath)) {
        navigate(homePath, { replace: true });
      }
      return;
    }
    setTabs((prev) => {
      if (prev.some((t) => t.path === next.path)) return prev;
      const home = homeTab(homePath, flat);
      const base = prev.some((t) => t.path === home.path) ? prev : [home, ...prev];
      const merged = base.some((t) => t.path === next.path)
        ? base
        : [...base, next];
      const capped = capTabs(merged, next.path);
      return sameTabList(prev, capped) ? prev : capped;
    });
  }, [capTabs, flat, homePath, location.pathname, location.search, navigate]);

  const openTab = useCallback(
    (path: string) => {
      const known = resolveTab(path, flat, homePath);
      const key =
        known && !known.iframe
          ? known.component_key
          : flat?.find((item) => item.path === path)?.componentKey;
      if (currentPath.current !== path) navigate(path);
      prefetchComponent(key);
    },
    [flat, homePath, navigate],
  );

  const closeTab = useCallback(
    (path: string) => {
      const target = tabs.find((tab) => tab.path === path);
      if (!target?.closable) return;
      setTabs((prev) => {
        const index = prev.findIndex((tab) => tab.path === path);
        if (index < 0 || !prev[index]?.closable) return prev;
        const next = prev.filter((t) => t.path !== path);
        if (location.pathname === pathKey(path) || location.pathname === path) {
          const fallback = tabPathAfterClose(next, index) || homePath;
          queueMicrotask(() => navigate(fallback, { replace: true }));
        }
        return next;
      });
      setRemountKeys((prev) => {
        if (!(path in prev)) return prev;
        const next = { ...prev };
        delete next[path];
        return next;
      });
    },
    [homePath, location.pathname, navigate, tabs],
  );

  const closeOthers = useCallback(
    (path: string) => {
      setTabs((prev) => prev.filter((t) => !t.closable || t.path === path));
      if (location.pathname !== pathKey(path)) {
        navigate(path);
      }
    },
    [location.pathname, navigate],
  );

  const closeLeft = useCallback(
    (path: string) => {
      setTabs((prev) => {
        const next = closeTabsLeft(prev, path);
        if (!next.some((tab) => pathKey(tab.path) === location.pathname)) {
          const fallback =
            next.find((tab) => tab.path === path)?.path || next.at(-1)?.path || homePath;
          queueMicrotask(() => navigate(fallback, { replace: true }));
        }
        return next;
      });
    },
    [homePath, location.pathname, navigate],
  );

  const closeRight = useCallback(
    (path: string) => {
      setTabs((prev) => {
        const next = closeTabsRight(prev, path);
        if (!next.some((tab) => pathKey(tab.path) === location.pathname)) {
          const fallback =
            next.find((tab) => tab.path === path)?.path || next.at(-1)?.path || homePath;
          queueMicrotask(() => navigate(fallback, { replace: true }));
        }
        return next;
      });
    },
    [homePath, location.pathname, navigate],
  );

  const closeAll = useCallback(() => {
    const allowed = new Set((flat ?? []).map((item) => item.path));
    setTabs((prev) => {
      const keep = prev.filter((t) => !t.closable && allowed.has(t.path));
      return keep.length ? keep : [homeTab(homePath, flat)];
    });
    setRemountKeys({});
    navigate(homePath, { replace: true });
  }, [flat, homePath, navigate]);

  const reorderTabs = useCallback((activePath: string, overPath: string) => {
    setTabs((prev) => reorderTabList(prev, activePath, overPath));
  }, []);

  const refreshTab = useCallback((path?: string) => {
    const target = path || currentPath.current;
    invalidateTabQueries(target);
    setRemountKeys((prev) => ({
      ...prev,
      [target]: (prev[target] ?? 0) + 1,
    }));
  }, []);

  const value = useMemo(
    () => ({
      tabs: renderedTabs,
      remountKeys,
      openTab,
      closeTab,
      closeOthers,
      closeLeft,
      closeRight,
      closeAll,
      reorderTabs,
      refreshTab,
    }),
    [
      renderedTabs,
      remountKeys,
      openTab,
      closeTab,
      closeOthers,
      closeLeft,
      closeRight,
      closeAll,
      reorderTabs,
      refreshTab,
    ],
  );

  return (
    <TabActivePathContext.Provider value={location.pathname}>
      <Ctx.Provider value={value}>{children}</Ctx.Provider>
    </TabActivePathContext.Provider>
  );
}

export function useTabs() {
  return useContext(Ctx);
}

export function useTabActivePath(): string {
  return useContext(TabActivePathContext);
}

/** True inside the tab pane the shell is currently showing; hidden keep-alive panes get false. */
export const TabActiveContext = createContext(true);

export function useTabActive(): boolean {
  return useContext(TabActiveContext);
}
