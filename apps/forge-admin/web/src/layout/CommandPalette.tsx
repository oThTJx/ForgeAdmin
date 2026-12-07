import {
  AppstoreOutlined,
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
import { Empty, Input, Modal, type InputRef } from "antd";
import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { useMenus } from "../menu-context";
import { resolveI18n } from "../i18n";
import { useTabs } from "../tab-context";
import { useThemeSettings } from "../theme-context";
import { useCompactLayout } from "./compact";

type PaletteGroup = "actions" | "open" | "pages";

type PaletteItem = {
  key: string;
  label: string;
  hint: string;
  group: PaletteGroup;
  parentPath?: string;
  icon: ReactNode;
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
  const { flat } = useMenus();
  const { tabs, openTab, refreshTab } = useTabs();
  const { effectiveDark, update, lock } = useThemeSettings();
  const { mutate: logout } = useLogout();
  const { compact } = useCompactLayout();
  const [query, setQuery] = useState("");
  const [cursor, setCursor] = useState(0);
  const inputRef = useRef<InputRef>(null);
  const listRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (open) {
      setQuery("");
      setCursor(0);
    }
  }, [open]);

  const results = useMemo(() => {
    const actionHint = t("command.actions");
    const openHint = t("command.openTabs");
    const pageHint = t("command.pages");
    const actions: PaletteItem[] = [
      {
        key: "action:refresh",
        label: t("command.refreshTab"),
        hint: actionHint,
        group: "actions",
        icon: <ReloadOutlined />,
        run: () => {
          refreshTab();
          onClose();
        },
      },
      {
        key: "action:theme",
        label: t("command.toggleTheme"),
        hint: actionHint,
        group: "actions",
        icon: <BgColorsOutlined />,
        run: () => {
          update({ mode: effectiveDark ? "light" : "dark" });
          onClose();
        },
      },
      {
        key: "action:settings",
        label: t("command.openSettings"),
        hint: actionHint,
        group: "actions",
        icon: <SettingOutlined />,
        run: () => {
          onOpenSettings?.();
          onClose();
        },
      },
      {
        key: "action:lock",
        label: t("command.lock"),
        hint: actionHint,
        group: "actions",
        icon: <LockOutlined />,
        run: () => {
          lock();
          onClose();
        },
      },
      {
        key: "action:logout",
        label: t("command.logout"),
        hint: actionHint,
        group: "actions",
        icon: <LogoutOutlined />,
        run: () => {
          logout();
          onClose();
        },
      },
    ];

    const openPages: PaletteItem[] = tabs
      .filter(
        (tab, index, all) =>
          index > 0 &&
          all.findIndex((item) => item.path === tab.path) === index,
      )
      .map((tab) => ({
        key: `open:${tab.path}`,
        label: resolveI18n(tab.title_i18n, tab.title),
        hint: openHint,
        group: "open",
        icon: <AppstoreOutlined />,
        run: () => {
          openTab(tab.path);
          onClose();
        },
      }));

    const menus: PaletteItem[] = [
      ...(flat ?? []).map((item: MenuItem) => ({
        key: `menu:${item.path}`,
        label: item.title,
        hint: pageHint,
        group: "pages" as const,
        parentPath: item.parentPath,
        icon: <AppstoreOutlined />,
        run: () => {
          openTab(item.path);
          onClose();
        },
      })),
      ...(flat?.some((item) => item.path === "/profile")
        ? []
        : [
            {
              key: "menu:/profile",
              label: t("layout.profile"),
              hint: pageHint,
              group: "pages" as const,
              icon: <UserOutlined />,
              run: () => {
                openTab("/profile");
                onClose();
              },
            },
          ]),
    ];

    const items = [...actions, ...openPages, ...menus];
    const needle = query.trim().toLowerCase();
    return needle
      ? items.filter(
          (item) =>
            item.label.toLowerCase().includes(needle) ||
            item.key.toLowerCase().includes(needle) ||
            (item.parentPath?.toLowerCase().includes(needle) ?? false),
        )
      : items;
  }, [
    flat,
    lock,
    logout,
    onClose,
    onOpenSettings,
    openTab,
    query,
    refreshTab,
    effectiveDark,
    tabs,
    t,
    update,
  ]);

  useEffect(() => {
    setCursor((value) => Math.min(value, Math.max(results.length - 1, 0)));
  }, [results.length]);

  useEffect(() => {
    if (!open) return;
    const node = listRef.current?.querySelector<HTMLElement>(
      `[data-palette-index="${cursor}"]`,
    );
    node?.scrollIntoView?.({ block: "nearest" });
  }, [cursor, open]);

  const groupLabels: Record<PaletteGroup, string> = {
    actions: t("command.actions"),
    open: t("command.openTabs"),
    pages: t("command.pages"),
  };

  return (
    <Modal
      open={open}
      onCancel={onClose}
      footer={null}
      width={compact ? "calc(100vw - 24px)" : 560}
      centered
      destroyOnHidden
      afterOpenChange={(visible) => {
        if (visible) inputRef.current?.focus();
      }}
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
        aria-label={t("a11y.search")}
        role="combobox"
        aria-autocomplete="list"
        aria-expanded={open}
        aria-controls="forge-command-results"
        aria-activedescendant={
          results[cursor] ? `forge-command-${results[cursor].key}` : undefined
        }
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
          } else if (event.key === "Home") {
            event.preventDefault();
            setCursor(0);
          } else if (event.key === "End") {
            event.preventDefault();
            setCursor(Math.max(results.length - 1, 0));
          } else if (event.key === "Enter" && results[cursor]) {
            results[cursor].run();
          }
        }}
      />
      <div
        ref={listRef}
        id="forge-command-results"
        className="fa-command-list"
        role="listbox"
        aria-label={t("a11y.search")}
      >
        {results.length ? (
          results.map((item, index) => {
            const firstInGroup = index === 0 || results[index - 1]?.group !== item.group;
            return (
              <div key={item.key} role="presentation">
                {firstInGroup ? (
                  <div className="fa-command-group" aria-hidden>
                    {groupLabels[item.group]}
                  </div>
                ) : null}
                <button
                  id={`forge-command-${item.key}`}
                  type="button"
                  role="option"
                  aria-selected={index === cursor}
                  data-palette-index={index}
                  className={`fa-command-item${index === cursor ? " is-active" : ""}`}
                  onMouseEnter={() => setCursor(index)}
                  onClick={() => item.run()}
                >
                  <span>
                    {item.icon}
                    {item.label}
                  </span>
                  <span className="fa-command-hint">{item.hint}</span>
                </button>
              </div>
            );
          })
        ) : (
          <Empty image={Empty.PRESENTED_IMAGE_SIMPLE} description={t("common.noData")} />
        )}
      </div>
      <span className="fa-sr-only" aria-live="polite">
        {t("command.resultCount", { count: results.length })}
      </span>
      <div className="fa-command-footer">
        <span>↑ ↓</span>
        <span>Enter</span>
        <span>Esc</span>
      </div>
    </Modal>
  );
}
