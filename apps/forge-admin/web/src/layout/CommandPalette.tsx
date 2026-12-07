import {
  BgColorsOutlined,
  LockOutlined,
  LogoutOutlined,
  ReloadOutlined,
  SearchOutlined,
  SettingOutlined,
  UserOutlined,
} from "@ant-design/icons";
import type { MenuItem } from "@/admin";
import { useLogout } from "@refinedev/core";
import { Empty, Input, Modal, Tag, type InputRef } from "antd";
import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { useNavigate } from "react-router";
import { useMenus } from "../menu-context";
import { ensureComponent } from "../shell/prefetch";
import { useTabs } from "../tab-context";
import { useThemeSettings } from "../theme-context";
import { useCompactLayout } from "./compact";

type PaletteItem = {
  key: string;
  label: string;
  hint: string;
  icon?: ReactNode;
  run: () => void;
};

export function CommandPalette({
  open,
  onClose,
  onOpenSettings,
}: {
  open: boolean;
  onClose: () => void;
  onOpenSettings?: () => void;
}) {
  const { t } = useTranslation();
  const navigate = useNavigate();
  const { flat } = useMenus();
  const { refreshTab } = useTabs();
  const { settings, update, lock } = useThemeSettings();
  const { mutate: logout } = useLogout();
  const { compact } = useCompactLayout();
  const [query, setQuery] = useState("");
  const [cursor, setCursor] = useState(0);
  const inputRef = useRef<InputRef>(null);

  useEffect(() => {
    if (open) {
      setQuery("");
      setCursor(0);
      window.setTimeout(() => inputRef.current?.focus(), 60);
    }
  }, [open]);

  const results = useMemo(() => {
    const actions: PaletteItem[] = [
      {
        key: "action:refresh",
        label: t("command.refreshTab"),
        hint: t("command.actions"),
        icon: <ReloadOutlined />,
        run: () => {
          refreshTab();
          onClose();
        },
      },
      {
        key: "action:theme",
        label: t("command.toggleTheme"),
        hint: t("command.actions"),
        icon: <BgColorsOutlined />,
        run: () => {
          update({ mode: settings.mode === "dark" ? "light" : "dark" });
          onClose();
        },
      },
      {
        key: "action:settings",
        label: t("command.openSettings"),
        hint: t("command.actions"),
        icon: <SettingOutlined />,
        run: () => {
          onOpenSettings?.();
          onClose();
        },
      },
      {
        key: "action:lock",
        label: t("command.lock"),
        hint: t("command.actions"),
        icon: <LockOutlined />,
        run: () => {
          lock();
          onClose();
        },
      },
      {
        key: "action:logout",
        label: t("command.logout"),
        hint: t("command.actions"),
        icon: <LogoutOutlined />,
        run: () => {
          logout();
          onClose();
        },
      },
    ];

    const menus: PaletteItem[] = [
      ...(flat ?? []).map((item: MenuItem) => ({
        key: `menu:${item.path}`,
        label: item.title,
        hint: item.componentKey,
        run: () => {
          void ensureComponent(item.componentKey).finally(() => {
            navigate(item.path);
            onClose();
          });
        },
      })),
      {
        key: "menu:/profile",
        label: t("layout.profile"),
        hint: "profile",
        icon: <UserOutlined />,
        run: () => {
          void ensureComponent("profile").finally(() => {
            navigate("/profile");
            onClose();
          });
        },
      },
    ];

    const items = [...actions, ...menus];
    const needle = query.trim().toLowerCase();
    return needle
      ? items.filter(
          (item) =>
            item.label.toLowerCase().includes(needle) ||
            item.hint.toLowerCase().includes(needle) ||
            item.key.toLowerCase().includes(needle),
        )
      : items;
  }, [
    flat,
    lock,
    logout,
    navigate,
    onClose,
    onOpenSettings,
    query,
    refreshTab,
    settings.mode,
    t,
    update,
  ]);

  return (
    <Modal
      open={open}
      onCancel={onClose}
      footer={null}
      width={compact ? "calc(100vw - 24px)" : 560}
      centered
      destroyOnHidden
      className={`fa-command-modal${compact ? " is-compact" : ""}`}
      styles={
        compact
          ? {
              content: { padding: "12px 12px 8px" },
            }
          : undefined
      }
      title={null}
    >
      <Input
        ref={inputRef}
        size="large"
        variant="borderless"
        prefix={<SearchOutlined />}
        placeholder={t("common.searchPlaceholder")}
        value={query}
        onChange={(event) => {
          setQuery(event.target.value);
          setCursor(0);
        }}
        onKeyDown={(event) => {
          if (event.key === "ArrowDown") {
            event.preventDefault();
            setCursor((value) => Math.min(value + 1, Math.max(results.length - 1, 0)));
          } else if (event.key === "ArrowUp") {
            event.preventDefault();
            setCursor((value) => Math.max(value - 1, 0));
          } else if (event.key === "Enter" && results[cursor]) {
            results[cursor].run();
          }
        }}
      />
      <div className="fa-command-list">
        {results.length ? (
          results.map((item, index) => (
            <button
              key={item.key}
              type="button"
              className={`fa-command-item${index === cursor ? " is-active" : ""}`}
              onMouseEnter={() => setCursor(index)}
              onClick={() => item.run()}
            >
              <span>
                {item.icon ?? <Tag bordered={false}>{item.hint}</Tag>}
                {item.label}
              </span>
              <code>{item.hint}</code>
            </button>
          ))
        ) : (
          <Empty image={Empty.PRESENTED_IMAGE_SIMPLE} description={t("common.noData")} />
        )}
      </div>
      <div className="fa-command-footer">
        <span>↑ ↓</span>
        <span>Enter</span>
        <span>Esc</span>
      </div>
    </Modal>
  );
}
