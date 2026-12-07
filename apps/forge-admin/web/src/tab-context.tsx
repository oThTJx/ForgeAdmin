/* eslint-disable react-refresh/only-export-components */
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
import { clearResourceCache } from "./shell/resource-cache";
import {
  closeTabsLeft,
  closeTabsRight,
  reorderTabList,
  retainAllowedTabs,
  tabPathAfterClose,
  withActiveTab,
} from "./shell/tabs-ops";

export type AppTab = {
  path: string;
  title: string;
  title_i18n?: Record<string, string> | null;
  component_key: string;
  /** Affix home tab cannot be closed. */
  closable: boolean;
};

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
    return [...new Set(parsed.filter((path): path is string => typeof path === "string"))]
      .slice(0, MAX_RESTORED_TABS);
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

function resolveTab(path: string, flat: FlatMenu[] | null): AppTab | null {
  if (!flat) return null;
  const exact = flat.find((m) => m.path === path);
  if (exact) {
    return {
      path: exact.path,
      title: exact.title,
      title_i18n: exact.titleI18n,
      component_key: exact.componentKey,
      closable: exact.path !== "/dashboard" && exact.path !== flat[0]?.path,
    };
  }
  return null;
}

function homeTab(homePath: string, flat: FlatMenu[] | null): AppTab {
  return (
    resolveTab(homePath, flat) ?? {
      path: homePath,
      title: "工作台",
      title_i18n: { "zh-CN": "工作台", "en-US": "Dashboard" },
      component_key: "dashboard",
      closable: false,
    }
  );
}

export function TabProvider({ children }: { children: ReactNode }) {
  const { flat } = useMenus();
  const location = useLocation();
  const navigate = useNavigate();
  const [tabs, setTabs] = useState<AppTab[]>([]);
  const [remountKeys, setRemountKeys] = useState<Record<string, number>>({});
  const tabsHydrated = useRef(false);
  const currentPath = useRef(location.pathname);
  currentPath.current = location.pathname;

  const homePath = flat?.[0]?.path || "/dashboard";
  const activeTab = useMemo(
    () => resolveTab(location.pathname, flat),
    [flat, location.pathname],
  );
  const renderedTabs = useMemo(
    () => withActiveTab(tabs, activeTab, homeTab(homePath, flat)),
    [activeTab, flat, homePath, tabs],
  );

  useEffect(() => {
    if (tabsHydrated.current || flat === null || flat.length === 0) return;
    tabsHydrated.current = true;
    const home = homeTab(homePath, flat);
    const restored = readStoredTabPaths()
      .map((path) => resolveTab(path, flat))
      .filter((tab): tab is AppTab => tab !== null && tab.path !== home.path);
    setTabs([home, ...restored.slice(0, MAX_RESTORED_TABS - 1)]);
  }, [flat, homePath]);

  useEffect(() => {
    if (!tabsHydrated.current) return;
    persistTabPaths(tabs);
  }, [tabs]);

  useEffect(() => {
    if (!tabsHydrated.current || flat === null || flat.length === 0) return;
    const allowed = [...flat.map((item) => item.path), "/profile"];
    setTabs((previous) => retainAllowedTabs(previous, allowed));
  }, [flat]);

  useEffect(() => {
    if (flat === null || flat.length === 0) return;
    if (location.pathname === "/login") return;
    const next = resolveTab(location.pathname, flat);
    if (!next) {
      if (location.pathname !== homePath) {
        navigate(homePath, { replace: true, viewTransition: true });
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
  }, [flat, homePath, location.pathname, navigate]);

  const openTab = useCallback(
    (path: string) => {
      const known = resolveTab(path, flat);
      const key =
        known?.component_key ?? flat?.find((item) => item.path === path)?.componentKey;
      // Navigation must acknowledge the click immediately. The page registry
      // owns a preloaded module and the shell renders a page-shaped Suspense
      // fallback while a cold chunk finishes.
      navigate(path, { viewTransition: true });
      prefetchComponent(key);
    },
    [flat, navigate],
  );

  const closeTab = useCallback(
    (path: string) => {
      const target = tabs.find((tab) => tab.path === path);
      if (!target?.closable) return;
      // Closing a tab means discarding its page-owned state. Drop cross-mount
      // caches so reopening cannot briefly show rows from the previous visit.
      clearResourceCache();
      setTabs((prev) => {
        const index = prev.findIndex((tab) => tab.path === path);
        if (index < 0 || !prev[index]?.closable) return prev;
        const next = prev.filter((t) => t.path !== path);
        if (location.pathname === path) {
          const fallback = tabPathAfterClose(next, index) || homePath;
          queueMicrotask(() =>
            navigate(fallback, { replace: true, viewTransition: true }),
          );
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
        clearResourceCache();
      }
      setTabs((prev) => prev.filter((t) => !t.closable || t.path === path));
      if (location.pathname !== path) {
        navigate(path, { viewTransition: true });
      }
    },
    [location.pathname, navigate, tabs],
  );

  const closeLeft = useCallback((path: string) => {
    const index = tabs.findIndex((tab) => tab.path === path);
    if (index > 0 && tabs.slice(0, index).some((tab) => tab.closable)) {
      clearResourceCache();
    }
    setTabs((prev) => {
      const next = closeTabsLeft(prev, path);
      if (!next.some((tab) => tab.path === location.pathname)) {
        const fallback =
          next.find((tab) => tab.path === path)?.path || next.at(-1)?.path || homePath;
        queueMicrotask(() =>
          navigate(fallback, { replace: true, viewTransition: true }),
        );
      }
      return next;
    });
  }, [homePath, location.pathname, navigate, tabs]);

  const closeRight = useCallback((path: string) => {
    const index = tabs.findIndex((tab) => tab.path === path);
    if (index >= 0 && tabs.slice(index + 1).some((tab) => tab.closable)) {
      clearResourceCache();
    }
    setTabs((prev) => {
      const next = closeTabsRight(prev, path);
      if (!next.some((tab) => tab.path === location.pathname)) {
        const fallback =
          next.find((tab) => tab.path === path)?.path || next.at(-1)?.path || homePath;
        queueMicrotask(() =>
          navigate(fallback, { replace: true, viewTransition: true }),
        );
      }
      return next;
    });
  }, [homePath, location.pathname, navigate, tabs]);

  const closeAll = useCallback(() => {
    if (tabs.some((tab) => tab.closable)) clearResourceCache();
    setTabs((prev) => {
      const keep = prev.filter((t) => !t.closable);
      return keep.length ? keep : [homeTab(homePath, flat)];
    });
    setRemountKeys({});
    navigate(homePath, { replace: true, viewTransition: true });
  }, [flat, homePath, navigate, tabs]);

  const reorderTabs = useCallback((activePath: string, overPath: string) => {
    setTabs((prev) => reorderTabList(prev, activePath, overPath));
  }, []);

  const refreshTab = useCallback(
    (path?: string) => {
      const target = path || currentPath.current;
      clearResourceCache();
      setRemountKeys((prev) => ({
        ...prev,
        [target]: (prev[target] ?? 0) + 1,
      }));
    },
    [],
  );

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
