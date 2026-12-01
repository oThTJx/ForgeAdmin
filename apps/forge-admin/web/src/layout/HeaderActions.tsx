import { LogoutOutlined, SearchOutlined, SettingOutlined, UserOutlined } from "@ant-design/icons";
import { useGetIdentity, useLogout } from "@refinedev/core";
import { Avatar, Button, Dropdown, Space, Tooltip } from "antd";
import { useTranslation } from "react-i18next";
import { useNavigate } from "react-router";
import { LanguageSwitcher } from "../i18n/LanguageSwitcher";
import { NotificationBell } from "./NotificationBell";

export function HeaderActions({
  onOpenCommand,
  onOpenSettings,
}: {
  onOpenCommand: () => void;
  onOpenSettings: () => void;
}) {
  const { t } = useTranslation();
  const navigate = useNavigate();
  const { mutate: logout } = useLogout();
  const { data: identity } = useGetIdentity<{ name?: string; id?: string }>();

  return (
    <Space size={4} className="fa-header-actions">
      <Tooltip title={`${t("common.search")} · Ctrl K`}>
        <Button
          type="text"
          icon={<SearchOutlined />}
          onClick={onOpenCommand}
          className="fa-header-action"
        >
          <span className="fa-hide-sm">{t("common.search")}</span>
        </Button>
      </Tooltip>
      <NotificationBell />
      <LanguageSwitcher />
      <Tooltip title={t("layout.settings")}>
        <Button
          type="text"
          icon={<SettingOutlined />}
          className="fa-header-action"
          onClick={onOpenSettings}
        />
      </Tooltip>
      <Dropdown
        menu={{
          items: [
            {
              key: "profile",
              icon: <UserOutlined />,
              label: t("layout.profile"),
              onClick: () => navigate("/profile"),
            },
            { type: "divider" },
            {
              key: "logout",
              icon: <LogoutOutlined />,
              danger: true,
              label: t("auth.logout"),
              onClick: () => logout(),
            },
          ],
        }}
      >
        <span className="fa-user-chip">
          <Space size={8}>
            <Avatar size={28} icon={<UserOutlined />} />
            <span className="fa-hide-sm">{identity?.name || "user"}</span>
          </Space>
        </span>
      </Dropdown>
    </Space>
  );
}
