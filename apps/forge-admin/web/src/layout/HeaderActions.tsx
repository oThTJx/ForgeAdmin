import {
  ApartmentOutlined,
  AppstoreOutlined,
  CompressOutlined,
  ExpandOutlined,
  LockOutlined,
  LogoutOutlined,
  MoonOutlined,
  RobotOutlined,
  SearchOutlined,
  SettingOutlined,
  SunOutlined,
  TranslationOutlined,
  UserOutlined,
} from "@ant-design/icons";
import { useAuth } from "@/runtime/auth/auth-provider";
import { useIdentity } from "@/core/auth/identity";
import { sessionScopeTenantId } from "@/core/auth/session-scope";
import { App, Avatar, Button, Dropdown, Space, Tooltip } from "antd";
import type { MenuProps } from "antd";
import { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { client } from "@/runtime/forge-client";
import i18n, { setLocale, type Locale } from "@/core/i18n";
import { LanguageSwitcher } from "@/ui/LanguageSwitcher";
import { useTabs } from "@/runtime/tab-context";
import { useThemeSettings } from "@/runtime/theme-context";
import { useCompactLayout } from "@/ui/compact";
import { NotificationBell } from "./NotificationBell";
import { SessionContextBadge } from "./SessionContextBadge";
import { shouldShowTenantSwitcher, switchTenant } from "./TenantSwitcher";
import { bumpSessionGeneration } from "@/core/auth/session-generation";
import { postLoginPath } from "@/core/auth/post-login-nav";

export function HeaderActions({
  onOpenCommand,
  onOpenSettings,
  assistantPath,
  compact: compactProp,
}: {
  onOpenCommand: () => void;
  onOpenSettings: () => void;
  assistantPath?: string;
  compact?: boolean;
}) {
  const { t } = useTranslation();
  const { openTab } = useTabs();
  const { logout } = useAuth();
  const { message } = App.useApp();
  const { data: identity } = useIdentity();
  const { lock, effectiveDark, update } = useThemeSettings();
  const { compact: compactHook } = useCompactLayout();
  const compact = compactProp ?? compactHook;
  const [fullscreen, setFullscreen] = useState(false);
  const currentLocale: Locale = i18n.language.startsWith("zh") ? "zh-CN" : "en-US";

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

  const changeLocale = useCallback(async (locale: Locale) => {
    await setLocale(locale);
    try {
      await client.post("/auth/locale", { locale });
    } catch {
      /* unauthenticated or preference still applies locally */
    }
  }, []);

  const changeTenant = useCallback(
    async (tenantId: string) => {
      try {
        await switchTenant(tenantId);
      } catch (err) {
        message.error((err as Error).message);
      }
    },
    [message],
  );

  const returnTenantBase = useCallback(async () => {
    try {
      const res = await client.post<{
        scope?: string;
        product_id?: string | null;
        tenant_product_id?: string | null;
        product_selection_required?: boolean;
      }>("/admin/session/base", {});
      bumpSessionGeneration();
      window.location.assign(postLoginPath(res));
    } catch (err) {
      message.error((err as Error).message);
    }
  }, [message]);

  const currentTenantId = sessionScopeTenantId(identity);
  const memberships = identity?.memberships ?? [];
  const showProductSwitch =
    identity?.domain === "tenant" && (identity?.products?.length ?? 0) > 0;
  const showReturnBase =
    identity?.domain === "tenant" && identity?.scope === "product";

  const userMenuItems: MenuProps["items"] = [
    {
      key: "profile",
      icon: <UserOutlined aria-hidden="true" />,
      label: t("layout.profile"),
      onClick: () => openTab("/profile"),
    },
    ...(assistantPath
      ? [
          {
            key: "assistant",
            icon: <RobotOutlined aria-hidden="true" />,
            label: t("assistant.title"),
            onClick: () => openTab(assistantPath),
          },
        ]
      : []),
    ...(showProductSwitch
      ? [
          {
            key: "switch-product",
            icon: <AppstoreOutlined aria-hidden="true" />,
            label: t("layout.switchProduct"),
            onClick: () => window.location.assign("/select-product"),
          },
        ]
      : []),
    ...(showReturnBase
      ? [
          {
            key: "return-base",
            icon: <ApartmentOutlined aria-hidden="true" />,
            label: t("layout.returnTenantBase"),
            onClick: () => void returnTenantBase(),
          },
        ]
      : []),
    ...(shouldShowTenantSwitcher(identity)
      ? [
          {
            key: "switch-tenant",
            icon: <ApartmentOutlined aria-hidden="true" />,
            label: t("layout.switchTenant"),
            children: memberships.map((membership) => ({
              key: `tenant:${membership.tenant_id}`,
              label: membership.name ?? membership.tenant_name ?? membership.tenant_id,
              disabled: membership.tenant_id === currentTenantId,
              onClick: () => void changeTenant(membership.tenant_id),
            })),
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
    ...(compact
      ? [
          {
            key: "language",
            icon: <TranslationOutlined aria-hidden="true" />,
            label: t("layout.language"),
            children: [
              {
                key: "zh-CN",
                label: "简体中文",
                disabled: currentLocale === "zh-CN",
                onClick: () => void changeLocale("zh-CN"),
              },
              {
                key: "en-US",
                label: "English",
                disabled: currentLocale === "en-US",
                onClick: () => void changeLocale("en-US"),
              },
            ],
          },
        ]
      : []),
    { type: "divider" as const },
    {
      key: "logout",
      icon: <LogoutOutlined aria-hidden="true" />,
      danger: true,
      label: t("auth.logout"),
      onClick: () => logout(),
    },
  ];

  return (
    <Space size={4} className={`fa-header-actions${compact ? " is-compact" : ""}`}>
      {!compact ? <SessionContextBadge /> : null}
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
      {assistantPath && !compact ? (
        <Tooltip title={t("assistant.title")}>
          <Button
            type="text"
            icon={<RobotOutlined aria-hidden="true" />}
            className="fa-header-action fa-desktop-only"
            onClick={() => openTab(assistantPath)}
            aria-label={t("assistant.title")}
          />
        </Tooltip>
      ) : null}
      {!compact ? (
        <Tooltip
          title={
            effectiveDark ? t("theme.switchToLight") : t("theme.switchToDark")
          }
        >
          <Button
            type="text"
            icon={
              effectiveDark ? (
                <SunOutlined aria-hidden="true" />
              ) : (
                <MoonOutlined aria-hidden="true" />
              )
            }
            className="fa-header-action fa-desktop-only"
            onClick={() => update({ mode: effectiveDark ? "light" : "dark" })}
            aria-label={
              effectiveDark ? t("theme.switchToLight") : t("theme.switchToDark")
            }
          />
        </Tooltip>
      ) : null}
      {compact ? null : <LanguageSwitcher />}
      {!compact ? (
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
      ) : null}
      {!compact ? (
        <Tooltip title={t("lock.action")}>
          <Button
            type="text"
            icon={<LockOutlined aria-hidden="true" />}
            className="fa-header-action fa-desktop-only"
            onClick={lock}
            aria-label={t("lock.action")}
          />
        </Tooltip>
      ) : null}
      {!compact ? (
        <Tooltip title={t("layout.settings")}>
          <Button
            type="text"
            icon={<SettingOutlined aria-hidden="true" />}
            className="fa-header-action fa-desktop-only"
            onClick={onOpenSettings}
            aria-label={t("a11y.settings")}
          />
        </Tooltip>
      ) : null}
      <Dropdown
        menu={{ items: userMenuItems, triggerSubMenuAction: "click" }}
        trigger={["click"]}
      >
        <button type="button" className="fa-user-chip" aria-label={t("layout.profile")}>
          <Space size={8}>
            <Avatar size={28} icon={<UserOutlined aria-hidden="true" />} />
            <span className="fa-hide-sm">{identity?.displayName || "user"}</span>
          </Space>
        </button>
      </Dropdown>
    </Space>
  );
}
