/* eslint-disable react-refresh/only-export-components */
import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useState,
  type ReactNode,
} from "react";
import { useLocation, useNavigate } from "react-router";
import { useMenus, type FlatMenu } from "./menu-context";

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
  openTab: (path: string) => void;
  closeTab: (path: string) => void;
  closeOthers: (path: string) => void;
  closeAll: () => void;
};

const Ctx = createContext<TabCtx>({
  tabs: [],
  active: "/dashboard",
  openTab: () => {},
  closeTab: () => {},
  closeOthers: () => {},
  closeAll: () => {},
});

function resolveTab(
  path: string,
  flat: FlatMenu[] | null,
): AppTab | null {
  if (!flat) return null;
  const exact = flat.find((m) => m.path === path);
  if (exact) {
    return {
      path: exact.path,
      title: exact.title,
      title_i18n: exact.title_i18n,
      component_key: exact.component_key,
      closable: exact.path !== "/dashboard",
    };
  }
  if (path === "/biz/orders/create") {
    return {
      path,
      title: "新建订单",
      title_i18n: { "zh-CN": "新建订单", "en-US": "New order" },
      component_key: "biz.orders.create",
      closable: true,
    };
  }
  if (path.startsWith("/biz/orders/edit/")) {
    return {
      path,
      title: "编辑订单",
      title_i18n: { "zh-CN": "编辑订单", "en-US": "Edit order" },
      component_key: "biz.orders.edit",
      closable: true,
    };
  }
  if (path.startsWith("/biz/orders/show/")) {
    return {
      path,
      title: "订单详情",
      title_i18n: { "zh-CN": "订单详情", "en-US": "Order details" },
      component_key: "biz.orders.show",
      closable: true,
    };
  }
  return null;
}

export function TabProvider({ children }: { children: ReactNode }) {
  const { flat } = useMenus();
  const location = useLocation();
  const navigate = useNavigate();
  const [tabs, setTabs] = useState<AppTab[]>([]);

  const homePath = flat?.[0]?.path || "/dashboard";

  // Sync URL → tabs (open / activate).
  useEffect(() => {
    if (flat === null) return;
    if (location.pathname === "/login") return;
    const next = resolveTab(location.pathname, flat);
    if (!next) {
      if (location.pathname !== homePath) navigate(homePath, { replace: true });
      return;
    }
    setTabs((prev) => {
      if (prev.some((t) => t.path === next.path)) return prev;
      // Ensure home exists first.
      const home = resolveTab(homePath, flat);
      const base =
        home && !prev.some((t) => t.path === home.path) ? [home] : prev;
      if (base.some((t) => t.path === next.path)) return base;
      return [...base, next];
    });
  }, [flat, homePath, location.pathname, navigate]);

  const openTab = useCallback(
    (path: string) => {
      navigate(path);
    },
    [navigate],
  );

  const closeTab = useCallback(
    (path: string) => {
      setTabs((prev) => {
        const target = prev.find((t) => t.path === path);
        if (!target || !target.closable) return prev;
        return prev.filter((t) => t.path !== path);
      });
      if (location.pathname === path) {
        const fallback =
          tabs.filter((t) => t.path !== path).slice(-1)[0]?.path || homePath;
        navigate(fallback);
      }
    },
    [homePath, location.pathname, navigate, tabs],
  );

  const closeOthers = useCallback(
    (path: string) => {
      setTabs((prev) => prev.filter((t) => !t.closable || t.path === path));
      if (location.pathname !== path) navigate(path);
    },
    [location.pathname, navigate],
  );

  const closeAll = useCallback(() => {
    setTabs((prev) => {
      const keep = prev.filter((t) => !t.closable);
      return keep.length
        ? keep
        : [
            {
              path: homePath,
              title: "工作台",
              title_i18n: { "zh-CN": "工作台", "en-US": "Dashboard" },
              component_key: "dashboard",
              closable: false,
            },
          ];
    });
    navigate(homePath);
  }, [homePath, navigate]);

  const value = useMemo(
    () => ({
      tabs,
      active: location.pathname,
      openTab,
      closeTab,
      closeOthers,
      closeAll,
    }),
    [tabs, location.pathname, openTab, closeTab, closeOthers, closeAll],
  );

  return <Ctx.Provider value={value}>{children}</Ctx.Provider>;
}

export function useTabs() {
  return useContext(Ctx);
}
