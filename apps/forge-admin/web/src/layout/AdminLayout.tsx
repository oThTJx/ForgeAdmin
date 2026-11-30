import {
  AuditOutlined,
  ApartmentOutlined,
  AppstoreOutlined,
  BookOutlined,
  CloudServerOutlined,
  DashboardOutlined,
  DatabaseOutlined,
  FileOutlined,
  FolderOutlined,
  LogoutOutlined,
  MenuOutlined,
  SettingOutlined,
  TeamOutlined,
  UserOutlined,
} from "@ant-design/icons";
import { ProLayout } from "@ant-design/pro-components";
import { useGetIdentity, useLogout } from "@refinedev/core";
import { Dropdown, theme } from "antd";
import { useMemo, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { resolveI18n } from "../i18n";
import { useLocation, useNavigate } from "react-router";
import type { MenuNode } from "../api";
import { LanguageSwitcher } from "../i18n/LanguageSwitcher";
import { NotificationBell } from "./NotificationBell";
import { useMenus } from "../menu-context";
import { MultiTabs } from "./MultiTabs";
import { TabKeepAlive } from "./TabKeepAlive";

const iconFor = (key?: string | null, path?: string | null): ReactNode => {
  const k = `${key || ""} ${path || ""}`;
  if (k.includes("dashboard") || path === "/dashboard") return <DashboardOutlined />;
  if (k.includes("user")) return <UserOutlined />;
  if (k.includes("role")) return <TeamOutlined />;
  if (k.includes("menu")) return <MenuOutlined />;
  if (k.includes("dept")) return <ApartmentOutlined />;
  if (k.includes("dict")) return <BookOutlined />;
  if (k.includes("param")) return <SettingOutlined />;
  if (k.includes("session")) return <CloudServerOutlined />;
  if (k.includes("login")) return <AuditOutlined />;
  if (k.includes("audit")) return <AuditOutlined />;
  if (k.includes("job")) return <DatabaseOutlined />;
  if (k.includes("file")) return <FileOutlined />;
  if (k.includes("order")) return <AppstoreOutlined />;
  if (k.includes("profile")) return <UserOutlined />;
  return <FolderOutlined />;
};

type ProRoute = {
  path?: string;
  name?: string;
  icon?: ReactNode;
  routes?: ProRoute[];
};

function toProRoutes(nodes: MenuNode[]): ProRoute[] {
  return nodes
    .filter((n) => n.menu_type !== "button")
    .map((n) => ({
      path: n.path || undefined,
      name: resolveI18n(n.title_i18n, n.title),
      icon: iconFor(n.component_key, n.path),
      routes: n.children?.length ? toProRoutes(n.children) : undefined,
    }));
}

export function AdminLayout() {
  const navigate = useNavigate();
  const location = useLocation();
  const { mutate: logout } = useLogout();
  const { data: identity } = useGetIdentity<{ name?: string; id?: string }>();
  const { tree } = useMenus();
  const { token } = theme.useToken();
  const { t, i18n } = useTranslation();

  const route = useMemo(() => {
    void i18n.language; // recompute titles when the language changes
    return { path: "/", routes: toProRoutes(tree) };
  }, [tree, i18n.language]);

  return (
    <div style={{ height: "100vh", overflow: "auto" }}>
      <ProLayout
        title="Forge Admin"
        layout="mix"
        fixSiderbar
        fixedHeader
        location={{ pathname: location.pathname }}
        route={route}
        token={{
          header: {
            colorBgHeader: token.colorBgContainer,
            colorHeaderTitle: token.colorText,
          },
          sider: {
            colorMenuBackground: "#001529",
            colorTextMenu: "rgba(255,255,255,0.75)",
            colorTextMenuSelected: "#fff",
            colorBgMenuItemSelected: token.colorPrimary,
          },
        }}
        actionsRender={() => [
          <NotificationBell key="notifications" />,
          <LanguageSwitcher key="lang" />,
          <Dropdown
            key="user"
            menu={{
              items: [
                {
                  key: "profile",
                  icon: <UserOutlined />,
                  label: t("layout.profile"),
                  onClick: () => navigate("/profile"),
                },
                {
                  key: "logout",
                  icon: <LogoutOutlined />,
                  label: t("auth.logout"),
                  onClick: () => logout(),
                },
              ],
            }}
          >
            <span style={{ cursor: "pointer", paddingInline: 8 }}>
              {identity?.name || "user"}
            </span>
          </Dropdown>,
        ]}
        menuItemRender={(item, dom) => (
          <a
            onClick={(e) => {
              e.preventDefault();
              if (item.path) navigate(item.path);
            }}
          >
            {dom}
          </a>
        )}
        onMenuHeaderClick={() => navigate("/dashboard")}
      >
        <MultiTabs />
        <TabKeepAlive />
      </ProLayout>
    </div>
  );
}
