import {
  CompressOutlined,
  ExpandOutlined,
  LockOutlined,
  LogoutOutlined,
  RobotOutlined,
  SearchOutlined,
  SettingOutlined,
  UserOutlined,
} from "@ant-design/icons";
import { useGetIdentity, useLogout } from "@refinedev/core";
import { Avatar, Button, Dropdown, Space, Tooltip } from "antd";
import { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { useNavigate } from "react-router";
import { LanguageSwitcher } from "../i18n/LanguageSwitcher";
import { useThemeSettings } from "../theme-context";
import { NotificationBell } from "./NotificationBell";

export function HeaderActions({
  onOpenCommand,
  onOpenSettings,
  assistantPath,
}: {
  onOpenCommand: () => void;
  onOpenSettings: () => void;
  assistantPath?: string;
}) {
  const { t } = useTranslation();
  const navigate = useNavigate();
  const { mutate: logout } = useLogout();
  const { data: identity } = useGetIdentity<{ name?: string; id?: string }>();
  const { lock } = useThemeSettings();
  const [fullscreen, setFullscreen] = useState(false);

  useEffect(() => {
    const sync = () => setFullscreen(Boolean(document.fullscreenElement));
    document.addEventListener("fullscreenchange", sync);
    return () => document.removeEventListener("fullscreenchange", sync);
  }, []);

  const toggleFullscreen = useCallback(async () => {
    try {
      if (document.fullscreenElement) {
        await document.exitFullscreen();
      } else {
        await document.documentElement.requestFullscreen();
      }
    } catch {
      /* browser may deny fullscreen */
    }
  }, []);

  return (
    <Space size={4} className="fa-header-actions">
      <button
        type="button"
        onClick={onOpenCommand}
        className="fa-command-trigger"
        aria-label={t("a11y.search")}
        title={`${t("a11y.search")} · Ctrl K`}
      >
        <SearchOutlined aria-hidden="true" />
        <span className="fa-command-label">{t("a11y.search")}</span>
        <kbd>Ctrl K</kbd>
      </button>
      <NotificationBell />
      {assistantPath ? (
        <Tooltip title={t("assistant.title")}>
          <Button
            type="text"
            icon={<RobotOutlined aria-hidden="true" />}
            className="fa-header-action fa-desktop-only"
            onClick={() => navigate(assistantPath)}
            aria-label={t("assistant.title")}
          />
        </Tooltip>
      ) : null}
      <LanguageSwitcher />
      <Tooltip title={fullscreen ? t("layout.exitFullscreen") : t("layout.fullscreen")}>
        <Button
          type="text"
          icon={
            fullscreen ? (
              <CompressOutlined aria-hidden="true" />
            ) : (
              <ExpandOutlined aria-hidden="true" />
            )
          }
          className="fa-header-action fa-desktop-only"
          onClick={() => void toggleFullscreen()}
          aria-label={fullscreen ? t("layout.exitFullscreen") : t("layout.fullscreen")}
        />
      </Tooltip>
      <Tooltip title={t("lock.action")}>
        <Button
          type="text"
          icon={<LockOutlined aria-hidden="true" />}
          className="fa-header-action fa-desktop-only"
          onClick={lock}
          aria-label={t("lock.action")}
        />
      </Tooltip>
      <Tooltip title={t("layout.settings")}>
        <Button
          type="text"
          icon={<SettingOutlined aria-hidden="true" />}
          className="fa-header-action fa-desktop-only"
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
            ...(assistantPath
              ? [
                  {
                    key: "assistant",
                    icon: <RobotOutlined aria-hidden="true" />,
                    label: t("assistant.title"),
                    onClick: () => navigate(assistantPath),
                  },
                ]
              : []),
            {
              key: "settings",
              icon: <SettingOutlined aria-hidden="true" />,
              label: t("layout.settings"),
              onClick: onOpenSettings,
            },
            {
              key: "lock",
              icon: <LockOutlined aria-hidden="true" />,
              label: t("lock.action"),
              onClick: () => lock(),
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
        <button
          type="button"
          className="fa-user-chip"
          aria-label={t("layout.profile")}
        >
          <Space size={8}>
            <Avatar size={28} icon={<UserOutlined aria-hidden="true" />} />
            <span className="fa-hide-sm">{identity?.name || "user"}</span>
          </Space>
        </button>
      </Dropdown>
    </Space>
  );
}
