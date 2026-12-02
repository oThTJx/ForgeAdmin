import { SearchOutlined, UserOutlined } from "@ant-design/icons";
import type { MenuItem } from "@forge/admin-core";
import { Empty, Input, Modal, Tag, type InputRef } from "antd";
import { useEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { useNavigate } from "react-router";
import { useMenus } from "../menu-context";

export function CommandPalette({ open, onClose }: { open: boolean; onClose: () => void }) {
  const { t } = useTranslation();
  const navigate = useNavigate();
  const { flat } = useMenus();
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
    const items: Array<{ path: string; label: string; hint: string }> = [
      ...(flat ?? []).map((item: MenuItem) => ({
        path: item.path,
        label: item.title,
        hint: item.componentKey,
      })),
      { path: "/profile", label: t("layout.profile"), hint: "profile" },
    ];
    const needle = query.trim().toLowerCase();
    return needle
      ? items.filter(
          (item) =>
            item.label.toLowerCase().includes(needle) ||
            item.path.toLowerCase().includes(needle) ||
            item.hint.toLowerCase().includes(needle),
        )
      : items;
  }, [flat, query, t]);

  const go = (path: string) => {
    navigate(path);
    onClose();
  };

  return (
    <Modal
      open={open}
      onCancel={onClose}
      footer={null}
      width={560}
      destroyOnHidden
      className="fa-command-modal"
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
            setCursor((value) => Math.min(value + 1, results.length - 1));
          } else if (event.key === "ArrowUp") {
            event.preventDefault();
            setCursor((value) => Math.max(value - 1, 0));
          } else if (event.key === "Enter" && results[cursor]) {
            go(results[cursor].path);
          }
        }}
      />
      <div className="fa-command-list">
        {results.length ? (
          results.map((item, index) => (
            <button
              key={item.path}
              type="button"
              className={`fa-command-item${index === cursor ? " is-active" : ""}`}
              onMouseEnter={() => setCursor(index)}
              onClick={() => go(item.path)}
            >
              <span>
                {item.hint === "profile" ? <UserOutlined /> : <Tag bordered={false}>{item.hint}</Tag>}
                {item.label}
              </span>
              <code>{item.path}</code>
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
