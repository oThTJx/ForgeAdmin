import {
  ApartmentOutlined,
  AppstoreOutlined,
  AuditOutlined,
  BookOutlined,
  CloudServerOutlined,
  ContactsOutlined,
  DashboardOutlined,
  DatabaseOutlined,
  FileOutlined,
  FolderOutlined,
  FundOutlined,
  MenuOutlined,
  SettingOutlined,
  TeamOutlined,
  UserOutlined,
} from "@ant-design/icons";
import { menuTrail, type Locale, type NavNode } from "@/admin";
import { ProLayout } from "@ant-design/pro-components";
import { Breadcrumb, theme } from "antd";
import {
  cloneElement,
  isValidElement,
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
import { CommandPalette } from "./CommandPalette";
import { HeaderActions } from "./HeaderActions";
import { MultiTabs } from "./MultiTabs";
import { SettingsDrawer } from "./SettingsDrawer";
import { TabKeepAlive } from "./TabKeepAlive";

const COLLAPSE_KEY = "forge_sider_collapsed";

function navIcon(key: string): ReactNode {
  switch (key) {
    case "dashboard":
      return <DashboardOutlined />;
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
    case "jobs":
      return <DatabaseOutlined />;
    case "files":
      return <FileOutlined />;
    case "orders":
      return <AppstoreOutlined />;
    case "crm":
      return <ContactsOutlined />;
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

function toProRoutes(nodes: NavNode[]): ProRoute[] {
  return nodes.map((node) => ({
    // Group nodes need a stable key for ProLayout; `dir:` paths are not navigable.
    path: node.path ?? node.key,
    name: node.title,
    icon: navIcon(node.iconKey),
    routes: node.children?.length ? toProRoutes(node.children) : undefined,
  }));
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
  const { tabs } = useTabs();
  const { settings, effectiveDark } = useThemeSettings();
  const { token } = theme.useToken();
  const { t, i18n } = useTranslation();
  const [collapsed, setCollapsed] = useState(readCollapsed);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [commandOpen, setCommandOpen] = useState(false);
  const isSide = settings.nav === "side";
  const locale = i18n.language as Locale;

  const route = useMemo(() => ({ path: "/", routes: toProRoutes(nav) }), [nav]);

  const home = flat?.[0]?.path || "/dashboard";

  const trail = useMemo(() => {
    const items = menuTrail(tree, location.pathname, locale);
    if (items.length) return items;
    if (location.pathname === "/profile") return [t("layout.profile")];
    return [];
  }, [tree, location.pathname, locale, t]);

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

  const onCollapse = (value: boolean) => {
    setCollapsed(value);
    try {
      localStorage.setItem(COLLAPSE_KEY, value ? "1" : "0");
    } catch {
      /* private mode */
    }
  };

  return (
    <div className="fa-shell">
      <ProLayout
        title="Forge Admin"
        logo={
          <span className="fa-logo" aria-hidden>
            F
          </span>
        }
        layout={settings.nav}
        navTheme={effectiveDark ? "realDark" : "light"}
        fixSiderbar
        fixedHeader
        siderWidth={236}
        collapsed={collapsed}
        onCollapse={onCollapse}
        collapsedButtonRender={(nextCollapsed, defaultDom) => {
          if (!isValidElement(defaultDom)) return defaultDom;
          return cloneElement(defaultDom as ReactElement<{ "aria-label"?: string }>, {
            "aria-label": nextCollapsed ? t("a11y.expand") : t("a11y.collapse"),
          });
        }}
        location={{ pathname: location.pathname }}
        route={route}
        token={{
          bgLayout: "transparent",
          sider: {
            colorMenuBackground: "var(--fa-sider-bg)",
            colorTextMenu: "var(--fa-menu-text)",
            colorTextMenuSelected: settings.primary,
            colorBgMenuItemSelected: "var(--fa-menu-selected-bg)",
            colorTextMenuTitle: "var(--fa-menu-text)",
            colorTextMenuItemHover: settings.primary,
            colorMenuItemDivider: "var(--fa-border)",
          },
          header: {
            colorBgHeader: "var(--fa-header-bg)",
            colorHeaderTitle: token.colorText,
            colorTextMenu: token.colorTextSecondary,
            colorTextMenuSelected: settings.primary,
          },
          pageContainer: {
            colorBgPageContainer: "transparent",
            paddingInlinePageContainerContent: 0,
            paddingBlockPageContainerContent: 0,
          },
        }}
        menuItemRender={(item, dom) => (
          <a
            onClick={(event) => {
              event.preventDefault();
              if (item.path && !item.path.startsWith("dir:")) navigate(item.path);
            }}
          >
            {dom}
          </a>
        )}
        actionsRender={
          isSide
            ? undefined
            : () => [
                <HeaderActions
                  key="actions"
                  onOpenCommand={() => setCommandOpen(true)}
                  onOpenSettings={() => setSettingsOpen(true)}
                />,
              ]
        }
        menuFooterRender={(props) =>
          props?.collapsed ? null : (
            <div className="fa-sider-footer">
              <span>Forge Admin</span>
              <span>v0.1</span>
            </div>
          )
        }
        onMenuHeaderClick={() => navigate(home)}
        contentStyle={{ padding: 0 }}
      >
        <div className="fa-content">
          {isSide ? (
            <div className="fa-topbar">
              <Breadcrumb
                className="fa-topbar-breadcrumb"
                items={[
                  {
                    title: (
                      <a
                        onClick={(event) => {
                          event.preventDefault();
                          navigate(home);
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
                ]}
              />
              <HeaderActions
                onOpenCommand={() => setCommandOpen(true)}
                onOpenSettings={() => setSettingsOpen(true)}
              />
            </div>
          ) : null}
          {tabs.length ? <MultiTabs /> : null}
          <div className="fa-page-body">
            <TabKeepAlive />
          </div>
        </div>
      </ProLayout>
      <SettingsDrawer open={settingsOpen} onClose={() => setSettingsOpen(false)} />
      <CommandPalette open={commandOpen} onClose={() => setCommandOpen(false)} />
    </div>
  );
}
