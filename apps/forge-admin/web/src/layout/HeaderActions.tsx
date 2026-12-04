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
          icon={<SearchOutlined aria-hidden="true" />}
          onClick={onOpenCommand}
          className="fa-header-action"
          aria-label={t("a11y.search")}
        >
          <span className="fa-hide-sm">{t("common.search")}</span>
        </Button>
      </Tooltip>
      <NotificationBell />
      <LanguageSwitcher />
      <Tooltip title={t("layout.settings")}>
        <Button
          type="text"
          icon={<SettingOutlined aria-hidden="true" />}
          className="fa-header-action"
          onClick={onOpenSettings}
          aria-label={t("a11y.settings")}
        />
      </Tooltip>
      <Dropdown
        menu={{
          items: [
            {
              key: "profile",
              icon: <UserOutlined aria-hidden="true" />,
              label: t("layout.profile"),
              onClick: () => navigate("/profile"),
            },
            { type: "divider" },
            {
              key: "logout",
              icon: <LogoutOutlined aria-hidden="true" />,
              danger: true,
              label: t("auth.logout"),
              onClick: () => logout(),
            },
          ],
        }}
      >
        <span className="fa-user-chip">
          <Space size={8}>
            <Avatar size={28} icon={<UserOutlined aria-hidden="true" />} />
            <span className="fa-hide-sm">{identity?.name || "user"}</span>
          </Space>
        </span>
      </Dropdown>
    </Space>
  );
}
