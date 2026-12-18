import { menuTrail, type NavNode } from "@/core/menu/runtime";
import { type Locale } from "@/core/platform/types";
import { ProLayout } from "@ant-design/pro-components";
import { Breadcrumb, Grid, theme } from "antd";
import {
  cloneElement,
  isValidElement,
  useCallback,
  useEffect,
  useMemo,
  useState,
  type ReactElement,
  type ReactNode,
} from "react";
import { useTranslation } from "react-i18next";
import { useLocation } from "react-router";
import { SchemaDriftBanner } from "@/ui/SchemaDriftBanner";
import { useMenus } from "@/runtime/menu-context";
import { prefetchComponent } from "@/runtime/prefetch";
import { useTabs } from "@/runtime/tab-context";
import { useThemeSettings } from "@/runtime/theme-context";
import { useCompactLayout } from "@/ui/compact";
import { CommandPalette } from "./CommandPalette";
import { HeaderActions } from "./HeaderActions";
import { LockScreen } from "./LockScreen";
import { MultiTabs } from "./MultiTabs";
import { SettingsDrawer } from "./SettingsDrawer";
import { TabKeepAlive } from "./TabKeepAlive";
import { Watermark } from "./Watermark";
import { AdminFooter } from "./AdminFooter";
import { SessionStaleGuard } from "./SessionStaleGuard";
import { ImpersonationBanner } from "./ImpersonationBanner";
import { toProRoutes } from "./pro-routes";

const COLLAPSE_KEY = "forge_sider_collapsed";

/** Disable Ant Design Menu's JS height accordion (ant-motion-collapse).
 *  Height measurement causes layout thrash on every open/close; mainstream
 *  siders (Linear / VS Code) keep expand/collapse instant and animate only
 *  the chevron. `motion` wins over antd's hardcoded `defaultMotions`. */
const MENU_MOTION_OFF = {
  motionAppear: false,
  motionEnter: false,
  motionLeave: false,
} as const;

/** Rebuild leaf labels so every row keeps a fixed icon rail. Nested leaves
 *  omit a glyph on purpose — empty slot still reserves space under the parent
 *  label (Pro BaseMenu would otherwise collapse the rail at level > 0). */
export function MenuLeafLabel({
  icon,
  name,
  badgeDot,
  badgeText,
}: {
  icon?: ReactNode;
  name?: ReactNode;
  badgeDot?: boolean;
  badgeText?: string | null;
}) {
  return (
    <div className="ant-pro-base-menu-inline-item-title fa-menu-leaf-title">
      <span
        className="ant-pro-base-menu-inline-item-icon fa-menu-leaf-icon"
        aria-hidden={icon ? undefined : true}
      >
        {icon ?? null}
      </span>
      <span className="ant-pro-base-menu-inline-item-text fa-menu-leaf-text">
        {name}
      </span>
      {badgeText?.trim() ? (
        <span className="fa-menu-badge" aria-hidden>
          {badgeText}
        </span>
      ) : badgeDot ? (
        <span className="fa-menu-badge-dot" aria-hidden />
      ) : null}
    </div>
  );
}

function leafPaths(node: NavNode): string[] {
  if (node.path) return [node.path];
  return node.children?.flatMap(leafPaths) ?? [];
}

function submenuKey(target: EventTarget | null): string | null {
  if (!(target instanceof Element)) return null;
  const id = target.closest(".ant-menu-submenu-title")?.getAttribute("data-menu-id");
  if (!id) return null;
  const marker = "/dir:";
  const index = id.lastIndexOf(marker);
  return index >= 0 ? id.slice(index + 1) : null;
}

function readCollapsed(): boolean {
  try {
    return localStorage.getItem(COLLAPSE_KEY) === "1";
  } catch {
    return false;
  }
}

export function AdminLayout() {
  const location = useLocation();
  const { nav, flat, tree } = useMenus();
  const { tabs, openTab } = useTabs();
  const { settings, effectiveDark } = useThemeSettings();
  const { token } = theme.useToken();
  const screens = Grid.useBreakpoint();
  const { compact } = useCompactLayout();
  const { t, i18n } = useTranslation();
  const [collapsed, setCollapsed] = useState(readCollapsed);
  const [mobileNavOpen, setMobileNavOpen] = useState(false);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [commandOpen, setCommandOpen] = useState(false);
  // Keep the operator's desktop navigation preference while temporarily
  // falling back to a drawer on narrow screens. Resizing back restores it
  // without silently overwriting the saved layout.
  const narrowNav = screens.lg === false;
  const effectiveNav = narrowNav ? "side" : settings.nav;
  const effectiveCollapsed = narrowNav ? !mobileNavOpen : collapsed;
  const isSide = effectiveNav === "side";
  const classicSider =
    settings.sidebarScheme === "classic" && effectiveNav !== "top";
  const minimalSider =
    settings.sidebarScheme === "minimal" && effectiveNav !== "top";
  const locale = i18n.language as Locale;

  // ProLayout 3.1.x memoizes menuData on `route.children`, not `route.routes`.
  // Keep the same array on both keys so an asynchronously hydrated nav tree
  // actually reaches the sider instead of leaving it empty after boot.
  const route = useMemo(() => {
    const routes = toProRoutes(nav);
    return { path: "/", children: routes, routes };
  }, [nav]);

  const preloadByPath = useMemo(() => {
    const map = new Map<string, string>();
    for (const entry of flat ?? []) {
      if (entry.path && entry.componentKey) {
        map.set(entry.path, entry.componentKey);
      }
    }
    return map;
  }, [flat]);

  const preloadByMenuKey = useMemo(
    () => new Map(nav.map((node) => [node.key, leafPaths(node)])),
    [nav],
  );
  const navByTarget = useMemo(() => {
    const index = new Map<string, NavNode>();
    const walk = (nodes: NavNode[]) => {
      for (const node of nodes) {
        index.set(node.key, node);
        if (node.path) index.set(node.path, node);
        if (node.children?.length) walk(node.children);
      }
    };
    walk(nav);
    return index;
  }, [nav]);

  const preload = useCallback(
    (path?: string) => {
      if (!path || path.startsWith("dir:")) return;
      prefetchComponent(preloadByPath.get(path));
    },
    [preloadByPath],
  );

  const preloadMenu = useCallback(
    (key: string) => {
      for (const path of preloadByMenuKey.get(key) ?? []) preload(path);
    },
    [preload, preloadByMenuKey],
  );

  const home = flat?.find((item) => item.visible !== false)?.path || flat?.[0]?.path || "/dashboard";

  const selectedPath = useMemo(() => {
    const current =
      flat?.find((item) => item.path === location.pathname) ??
      flat?.find((item) => item.path.split("?")[0] === location.pathname);
    return current?.activePath || location.pathname;
  }, [flat, location.pathname]);

  const trail = useMemo(() => {
    const items = menuTrail(tree, location.pathname, locale);
    if (items.length) return items;
    if (location.pathname === "/profile") return [t("layout.profile")];
    return [];
  }, [tree, location.pathname, locale, t]);
  const compactBreadcrumb = compact || screens.md === false;

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === "k") {
        event.preventDefault();
        setCommandOpen((open) => !open);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  useEffect(() => {
    setMobileNavOpen(false);
  }, [narrowNav]);

  const onCollapse = useCallback(
    (value: boolean) => {
      if (narrowNav) {
        setMobileNavOpen(!value);
        return;
      }
      setCollapsed(value);
      try {
        localStorage.setItem(COLLAPSE_KEY, value ? "1" : "0");
      } catch {
        /* private mode */
      }
    },
    [narrowNav],
  );

  const collapsedButtonRender = useCallback(
    (nextCollapsed?: boolean, defaultDom?: ReactNode) => {
      if (!isValidElement(defaultDom)) return defaultDom ?? null;
      return cloneElement(defaultDom as ReactElement<{ "aria-label"?: string }>, {
        "aria-label": nextCollapsed ? t("a11y.expand") : t("a11y.collapse"),
      });
    },
    [t],
  );

  const menuProps = useMemo(
    () => ({
      motion: MENU_MOTION_OFF,
      // ProLayout/Ant Menu default to prefix match; pin the exact leaf so
      // a parent path like `/system/infra/ai` cannot stay selected with
      // `/system/infra/ai/routes`.
      selectedKeys: [selectedPath],
      onMouseEnter: (event: { target: EventTarget }) => {
        const key = submenuKey(event.target);
        if (key) preloadMenu(key);
      },
    }),
    [preloadMenu, selectedPath],
  );

  const layoutLocation = useMemo(
    () => ({ pathname: selectedPath }),
    [selectedPath],
  );

  const layoutToken = useMemo(
    () => ({
      bgLayout: "transparent",
      sider: {
        colorMenuBackground: "var(--fa-sider-bg)",
        colorTextMenu: "var(--fa-menu-text)",
        colorTextMenuSelected: classicSider
          ? "var(--fa-sider-classic-text-active)"
          : settings.primary,
        colorBgMenuItemSelected: "var(--fa-menu-selected-bg)",
        colorTextMenuTitle: "var(--fa-menu-text)",
        colorTextMenuItemHover: classicSider
          ? "var(--fa-sider-classic-text-active)"
          : settings.primary,
        colorMenuItemDivider: classicSider
          ? "var(--fa-sider-classic-border)"
          : "var(--fa-border)",
        colorBgMenuItemHover: "var(--fa-sider-item-hover)",
      },
      header: {
        colorBgHeader: "var(--fa-header-bg)",
        colorHeaderTitle: token.colorText,
        colorTextMenu: token.colorTextSecondary,
        colorTextMenuSelected: settings.primary,
        heightLayoutHeader: 60,
      },
      pageContainer: {
        colorBgPageContainer: "transparent",
        paddingInlinePageContainerContent: 0,
        paddingBlockPageContainerContent: 0,
      },
    }),
    [
      classicSider,
      settings.primary,
      token.colorText,
      token.colorTextSecondary,
    ],
  );

  const subMenuItemRender = useCallback(
    (item: { path?: string | number; icon?: ReactNode; name?: ReactNode }) => {
      const node = navByTarget.get(String(item.path ?? ""));
      return (
        <MenuLeafLabel
          icon={item.icon}
          name={item.name}
          badgeDot={node?.badgeDot}
          badgeText={node?.badgeText}
        />
      );
    },
    [navByTarget],
  );

  const menuItemRender = useCallback(
    (item: { path?: string; icon?: ReactNode; name?: ReactNode }) => {
      const path = item.path;
      const node = path ? navByTarget.get(path) : undefined;
      const external = typeof path === "string" && /^https?:\/\//i.test(path);
      return (
        <a
          href={path && !path.startsWith("dir:") ? path : undefined}
          target={external ? "_blank" : undefined}
          rel={external ? "noopener noreferrer" : undefined}
          onMouseEnter={() => preload(path)}
          onFocus={() => preload(path)}
          onPointerDown={() => preload(path)}
          onClick={(event) => {
            if (external) {
              if (narrowNav) setMobileNavOpen(false);
              return;
            }
            event.preventDefault();
            if (path && !path.startsWith("dir:")) {
              openTab(path);
              if (narrowNav) setMobileNavOpen(false);
            }
          }}
        >
          <MenuLeafLabel
            icon={item.icon}
            name={item.name}
            badgeDot={node?.badgeDot}
            badgeText={node?.badgeText}
          />
        </a>
      );
    },
    [navByTarget, narrowNav, openTab, preload],
  );

  const assistantPath = flat?.find(
    (item) => item.componentKey === "ops.assistant",
  )?.path;

  const actionsRender = useMemo(
    () =>
      isSide
        ? undefined
        : () => [
            <HeaderActions
              key="actions"
              compact={compact}
              onOpenCommand={() => setCommandOpen(true)}
              onOpenSettings={() => setSettingsOpen(true)}
              assistantPath={assistantPath}
            />,
          ],
    [assistantPath, compact, isSide],
  );

  const menuFooterRender = useCallback(
    (props?: { collapsed?: boolean }) =>
      props?.collapsed ? null : (
        <div className="fa-sider-footer">
          <span className="fa-sider-footer-label">
            <i aria-hidden />
            {t("layout.siderFooter")}
          </span>
          <span className="fa-sider-footer-version">{t("layout.version")}</span>
        </div>
      ),
    [t],
  );

  const onMenuHeaderClick = useCallback(() => {
    openTab(home);
    if (narrowNav) setMobileNavOpen(false);
  }, [home, narrowNav, openTab]);

  const contentStyle = useMemo(() => ({ padding: 0 }), []);

  return (
    <div className="fa-shell">
      <SessionStaleGuard />
      <ImpersonationBanner />
      <a className="fa-skip-link" href="#forge-main-content">
        {t("a11y.skipToContent")}
      </a>
      <ProLayout
        title="Forge"
        logo={
          <span className="fa-logo" aria-hidden>
            F
          </span>
        }
        layout={effectiveNav}
        // Sider schemes are independent from content theme. Minimal stays light
        // even when the content uses dark mode.
        navTheme={effectiveDark && !minimalSider ? "realDark" : "light"}
        fixSiderbar={!narrowNav}
        fixedHeader
        breakpoint="lg"
        siderWidth={236}
        collapsed={effectiveCollapsed}
        onCollapse={onCollapse}
        collapsedButtonRender={collapsedButtonRender}
        menuProps={menuProps}
        location={layoutLocation}
        route={route}
        token={layoutToken}
        // Same icon-rail for leaves and nested submenu titles so siblings
        // (有下级 / 无下级) share one text column. Nested rows keep an empty
        // slot; only depth-0 routes pass a real glyph via toProRoutes.
        subMenuItemRender={subMenuItemRender}
        menuItemRender={menuItemRender}
        actionsRender={actionsRender}
        menuFooterRender={menuFooterRender}
        onMenuHeaderClick={onMenuHeaderClick}
        contentStyle={contentStyle}
      >
        <div className={`fa-content${isSide ? " is-side" : " is-top"}`}>
          <SchemaDriftBanner />
          {isSide ? (
            <div className="fa-topbar">
              <Breadcrumb
                className="fa-topbar-breadcrumb"
                items={
                  compactBreadcrumb
                    ? [
                        {
                          title: (
                            <span className="fa-crumb-current">
                              {trail.at(-1) ?? t("layout.home")}
                            </span>
                          ),
                        },
                      ]
                    : [
                        {
                          title: (
                            <a
                              href={home}
                              onClick={(event) => {
                                event.preventDefault();
                                openTab(home);
                              }}
                            >
                              {t("layout.home")}
                            </a>
                          ),
                        },
                        ...trail.map((title, index) => ({
                          title:
                            index === trail.length - 1 ? (
                              <span className="fa-crumb-current">{title}</span>
                            ) : (
                              title
                            ),
                        })),
                      ]
                }
              />
              <HeaderActions
                compact={compact}
                onOpenCommand={() => setCommandOpen(true)}
                onOpenSettings={() => setSettingsOpen(true)}
                assistantPath={assistantPath}
              />
            </div>
          ) : null}
          {settings.showTabs && tabs.length ? <MultiTabs /> : null}
          <main
            id="forge-main-content"
            className={`fa-page-body${settings.contentWidth === "fixed" ? " is-fixed" : ""}`}
            tabIndex={-1}
          >
            <Watermark />
            <TabKeepAlive />
          </main>
          <AdminFooter />
        </div>
      </ProLayout>
      <SettingsDrawer open={settingsOpen} onClose={() => setSettingsOpen(false)} />
      <CommandPalette
        open={commandOpen}
        onClose={() => setCommandOpen(false)}
        onOpenSettings={() => setSettingsOpen(true)}
      />
      <LockScreen />
    </div>
  );
}
