import {
  ApartmentOutlined,
  ApiOutlined,
  AppstoreOutlined,
  AuditOutlined,
  BookOutlined,
  CloudServerOutlined,
  ClusterOutlined,
  ContactsOutlined,
  ControlOutlined,
  DashboardOutlined,
  DatabaseOutlined,
  FileOutlined,
  FolderOutlined,
  FundOutlined,
  MailOutlined,
  MenuOutlined,
  MessageOutlined,
  RobotOutlined,
  SettingOutlined,
  TeamOutlined,
  ToolOutlined,
  UserOutlined,
} from "@ant-design/icons";
import { menuTrail, type Locale, type NavNode } from "@/admin";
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
import { useLocation, useNavigate } from "react-router";
import { useMenus } from "../menu-context";
import { useTabs } from "../tab-context";
import { useThemeSettings } from "../theme-context";
import { SchemaDriftBanner } from "../components/SchemaDriftBanner";
import { prefetchComponent } from "../shell/prefetch";
import { useCompactLayout } from "./compact";
import { CommandPalette } from "./CommandPalette";
import { HeaderActions } from "./HeaderActions";
import { LockScreen } from "./LockScreen";
import { MultiTabs } from "./MultiTabs";
import { SettingsDrawer } from "./SettingsDrawer";
import { TabKeepAlive } from "./TabKeepAlive";
import { Watermark } from "./Watermark";
import { AdminFooter } from "./AdminFooter";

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

function navIcon(key: string): ReactNode {
  switch (key) {
    case "dashboard":
      return <DashboardOutlined />;
    case "system":
      return <ControlOutlined />;
    case "users":
      return <UserOutlined />;
    case "roles":
      return <TeamOutlined />;
    case "menus":
      return <MenuOutlined />;
    case "depts":
      return <ApartmentOutlined />;
    case "dicts":
      return <BookOutlined />;
    case "params":
      return <SettingOutlined />;
    case "sessions":
      return <CloudServerOutlined />;
    case "login-logs":
      return <AuditOutlined />;
    case "audit":
      return <AuditOutlined />;
    case "monitor":
      return <FundOutlined />;
    case "ops":
      return <ToolOutlined />;
    case "jobs":
      return <DatabaseOutlined />;
    case "files":
      return <FileOutlined />;
    case "messaging":
      return <MessageOutlined />;
    case "infra":
      return <ClusterOutlined />;
    case "ai":
      return <RobotOutlined />;
    case "mail":
      return <MailOutlined />;
    case "orders":
      return <AppstoreOutlined />;
    case "crm":
      return <ContactsOutlined />;
    case "members":
      return <TeamOutlined />;
    case "assistant":
      return <ApiOutlined />;
    case "business":
      return <AppstoreOutlined />;
    case "profile":
      return <UserOutlined />;
    default:
      return <FolderOutlined />;
  }
}

type ProRoute = {
  path?: string;
  name?: string;
  icon?: ReactNode;
  routes?: ProRoute[];
};

/** Rebuild leaf labels so every row keeps a fixed icon rail. Nested leaves
 *  omit a glyph on purpose — empty slot still reserves space under the parent
 *  label (Pro BaseMenu would otherwise collapse the rail at level > 0). */
function MenuLeafLabel({ icon, name }: { icon?: ReactNode; name?: ReactNode }) {
  return (
    <div className="ant-pro-base-menu-inline-item-title fa-menu-leaf-title">
      <span
        className="ant-pro-base-menu-inline-item-icon fa-menu-leaf-icon"
        aria-hidden={icon ? undefined : true}
      >
        {icon ?? null}
      </span>
      <span className="ant-pro-base-menu-inline-item-text">{name}</span>
    </div>
  );
}

function toProRoutes(nodes: NavNode[], depth = 0): ProRoute[] {
  return nodes.map((node) => ({
    // Group nodes need a stable key for ProLayout; `dir:` paths are not navigable.
    path: node.path ?? node.key,
    name: node.title,
    // Only first-level rows get glyphs. Children keep an empty icon rail for
    // alignment — do not invent fallback icons that do not match the entry.
    icon: depth === 0 ? navIcon(node.iconKey) : undefined,
    routes: node.children?.length
      ? toProRoutes(node.children, depth + 1)
      : undefined,
  }));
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
  const navigate = useNavigate();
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

  const route = useMemo(() => ({ path: "/", routes: toProRoutes(nav) }), [nav]);

  const preloadByPath = useMemo(() => {
    const map = new Map<string, string>();
    for (const entry of flat ?? []) {
      if (entry.path) map.set(entry.path, entry.componentKey);
    }
    return map;
  }, [flat]);

  const preloadByMenuKey = useMemo(
    () => new Map(nav.map((node) => [node.key, leafPaths(node)])),
    [nav],
  );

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

  const home = flat?.[0]?.path || "/dashboard";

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

  const onCollapse = (value: boolean) => {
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
  };

  return (
    <div className="fa-shell">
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
        collapsedButtonRender={(nextCollapsed, defaultDom) => {
          if (!isValidElement(defaultDom)) return defaultDom;
          return cloneElement(defaultDom as ReactElement<{ "aria-label"?: string }>, {
            "aria-label": nextCollapsed ? t("a11y.expand") : t("a11y.collapse"),
          });
        }}
        menuProps={{
          motion: MENU_MOTION_OFF,
          onMouseEnter: (event) => {
            const key = submenuKey(event.target);
            if (key) preloadMenu(key);
          },
        }}
        location={{ pathname: location.pathname }}
        route={route}
        token={{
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
        }}
        // Same icon-rail for leaves and nested submenu titles so siblings
        // (有下级 / 无下级) share one text column. Nested rows keep an empty
        // slot; only depth-0 routes pass a real glyph via toProRoutes.
        subMenuItemRender={(item) => (
          <MenuLeafLabel icon={item.icon} name={item.name} />
        )}
        menuItemRender={(item) => (
          <a
            href={
              item.path && !item.path.startsWith("dir:") ? item.path : undefined
            }
            onMouseEnter={() => preload(item.path)}
            onFocus={() => preload(item.path)}
            onPointerDown={() => preload(item.path)}
            onClick={(event) => {
              event.preventDefault();
              if (item.path && !item.path.startsWith("dir:")) {
                const path = item.path;
                navigate(path, { viewTransition: true });
                if (narrowNav) setMobileNavOpen(false);
              }
            }}
          >
            <MenuLeafLabel icon={item.icon} name={item.name} />
          </a>
        )}
        actionsRender={
          isSide
            ? undefined
            : () => [
                <HeaderActions
                  key="actions"
                  compact={compact}
                  onOpenCommand={() => setCommandOpen(true)}
                  onOpenSettings={() => setSettingsOpen(true)}
                  assistantPath={
                    flat?.find((item) => item.componentKey === "ops.assistant")?.path
                  }
                />,
              ]
        }
        menuFooterRender={(props) =>
          props?.collapsed ? null : (
            <div className="fa-sider-footer">
              <span className="fa-sider-footer-label">
                <i aria-hidden />
                {t("layout.siderFooter")}
              </span>
              <span className="fa-sider-footer-version">{t("layout.version")}</span>
            </div>
          )
        }
        onMenuHeaderClick={() => {
          openTab(home);
          if (narrowNav) setMobileNavOpen(false);
        }}
        contentStyle={{ padding: 0 }}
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
                assistantPath={
                  flat?.find((item) => item.componentKey === "ops.assistant")?.path
                }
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
