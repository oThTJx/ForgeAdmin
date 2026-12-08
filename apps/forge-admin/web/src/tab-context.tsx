/* eslint-disable react-refresh/only-export-components */
import { findHomePath } from "@/admin";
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
import { useMenus, type FlatMenu } from "./menu-context";
import { prefetchComponent } from "./shell/prefetch";
import { clearQueryCache } from "./shell/query-cache";
import {
  closeTabsLeft,
  closeTabsRight,
  reorderTabList,
  retainAllowedTabs,
  tabPathAfterClose,
  withActiveTab,
} from "./shell/tabs-ops";
import {
  fixedTabsFromFlat,
  mergeFixedTabs,
  resolveTabMeta,
  syncTabsMeta,
  type AppTab,
} from "./shell/tabs-meta";

export type { AppTab };

type TabCtx = {
  tabs: AppTab[];
  active: string;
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
  active: "/dashboard",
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

const OPEN_TABS_KEY = "forge_open_tabs";
const MAX_RESTORED_TABS = 24;

function readStoredTabPaths(): string[] {
  try {
    const parsed = JSON.parse(sessionStorage.getItem(OPEN_TABS_KEY) ?? "[]") as unknown;
    if (!Array.isArray(parsed)) return [];
    return [...new Set(parsed.filter((path): path is string => typeof path === "string"))].slice(
      0,
      MAX_RESTORED_TABS,
    );
  } catch {
    return [];
  }
}

function persistTabPaths(tabs: AppTab[]) {
  try {
    sessionStorage.setItem(OPEN_TABS_KEY, JSON.stringify(tabs.map((tab) => tab.path)));
  } catch {
    /* private mode */
  }
}

function pathKey(path: string): string {
  return path.split("?")[0] || path;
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
  const location = useLocation();
  const navigate = useNavigate();
  const [tabs, setTabs] = useState<AppTab[]>([]);
  const [remountKeys, setRemountKeys] = useState<Record<string, number>>({});
  const tabsHydrated = useRef(false);
  const currentPath = useRef(location.pathname);
  currentPath.current = location.pathname;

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
    if (tabsHydrated.current || flat === null || flat.length === 0) return;
    tabsHydrated.current = true;
    const home = homeTab(homePath, flat);
    const fixed = fixedTabsFromFlat(flat, homePath).filter((tab) => tab.path !== home.path);
    const restored = readStoredTabPaths()
      .map((path) => resolveTab(path, flat, homePath))
      .filter((tab): tab is AppTab => tab !== null && tab.path !== home.path);
    setTabs(mergeFixedTabs([home, ...restored.slice(0, MAX_RESTORED_TABS - 1)], fixed));
  }, [flat, homePath]);

  useEffect(() => {
    if (!tabsHydrated.current) return;
    persistTabPaths(tabs);
  }, [tabs]);

  useEffect(() => {
    if (!tabsHydrated.current || flat === null || flat.length === 0) return;
    const allowed = flat.map((item) => item.path);
    setTabs((previous) => {
      const retained = retainAllowedTabs(previous, allowed);
      const synced = syncTabsMeta(retained, flat, homePath);
      return mergeFixedTabs(synced, fixedTabsFromFlat(flat, homePath));
    });
  }, [flat, homePath]);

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
      if (base.some((t) => t.path === next.path)) return base;
      return [...base, next];
    });
  }, [flat, homePath, location.pathname, location.search, navigate]);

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
      clearQueryCache();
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
      if (tabs.some((tab) => tab.closable && tab.path !== path)) {
        clearQueryCache();
      }
      setTabs((prev) => prev.filter((t) => !t.closable || t.path === path));
      if (location.pathname !== pathKey(path)) {
        navigate(path);
      }
    },
    [location.pathname, navigate, tabs],
  );

  const closeLeft = useCallback(
    (path: string) => {
      const index = tabs.findIndex((tab) => tab.path === path);
      if (index > 0 && tabs.slice(0, index).some((tab) => tab.closable)) {
        clearQueryCache();
      }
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
    [homePath, location.pathname, navigate, tabs],
  );

  const closeRight = useCallback(
    (path: string) => {
      const index = tabs.findIndex((tab) => tab.path === path);
      if (index >= 0 && tabs.slice(index + 1).some((tab) => tab.closable)) {
        clearQueryCache();
      }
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
    [homePath, location.pathname, navigate, tabs],
  );

  const closeAll = useCallback(() => {
    if (tabs.some((tab) => tab.closable)) clearQueryCache();
    const allowed = new Set((flat ?? []).map((item) => item.path));
    setTabs((prev) => {
      const keep = prev.filter((t) => !t.closable && allowed.has(t.path));
      return keep.length ? keep : [homeTab(homePath, flat)];
    });
    setRemountKeys({});
    navigate(homePath, { replace: true });
  }, [flat, homePath, navigate, tabs]);

  const reorderTabs = useCallback((activePath: string, overPath: string) => {
    setTabs((prev) => reorderTabList(prev, activePath, overPath));
  }, []);

  const refreshTab = useCallback((path?: string) => {
    const target = path || currentPath.current;
    clearQueryCache();
    setRemountKeys((prev) => ({
      ...prev,
      [target]: (prev[target] ?? 0) + 1,
    }));
  }, []);

  const value = useMemo(
    () => ({
      tabs: renderedTabs,
      active: location.pathname,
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
      location.pathname,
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

  return <Ctx.Provider value={value}>{children}</Ctx.Provider>;
}

export function useTabs() {
  return useContext(Ctx);
}

/** True inside the tab pane the shell is currently showing; hidden keep-alive panes get false. */
export const TabActiveContext = createContext(true);

export function useTabActive(): boolean {
  return useContext(TabActiveContext);
}
