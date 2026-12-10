import {
  ClearOutlined,
  DownOutlined,
  SearchOutlined,
} from "@ant-design/icons";
import { Button, Empty, Input, Popover, Segmented, Spin } from "antd";
import { useEffect, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import {
  availableIcons,
  ensureIconCollections,
  type IconPrefix,
} from "@/ui/icon-collections";
import { MenuIcon } from "@/ui/icon";

const PAGE = 96;

export type IconPickerProps = {
  value?: string | null;
  onChange?: (value: string | null) => void;
};

function prefixFromValue(value?: string | null): IconPrefix {
  return value?.startsWith("lucide:") ? "lucide" : "ri";
}

export function IconPicker({ value, onChange }: IconPickerProps) {
  const { t } = useTranslation();
  const [open, setOpen] = useState(false);
  const [prefix, setPrefix] = useState<IconPrefix>(() => prefixFromValue(value));
  const [ready, setReady] = useState(false);
  const [query, setQuery] = useState("");
  const [limit, setLimit] = useState(PAGE);

  useEffect(() => {
    let cancelled = false;
    void ensureIconCollections(["ri", "lucide"]).then(() => {
      if (!cancelled) setReady(true);
    });
    return () => {
      cancelled = true;
    };
  }, []);

  useEffect(() => {
    if (!open) return;
    setPrefix(prefixFromValue(value));
    setQuery("");
    setLimit(PAGE);
  }, [open, value]);

  const names = useMemo(() => {
    if (!ready) return [];
    const all = availableIcons(prefix);
    const needle = query.trim().toLowerCase();
    const filtered = needle
      ? all.filter((name) => name.includes(needle))
      : all;
    return filtered.slice(0, limit);
  }, [limit, prefix, query, ready]);

  const totalMatched = useMemo(() => {
    if (!ready) return 0;
    const all = availableIcons(prefix);
    const needle = query.trim().toLowerCase();
    if (!needle) return all.length;
    return all.filter((name) => name.includes(needle)).length;
  }, [prefix, query, ready]);

  const shortLabel = value
    ? value.includes(":")
      ? value.slice(value.indexOf(":") + 1)
      : value
    : null;

  const panel = (
    <div className="fa-icon-picker-panel">
      <Input
        allowClear
        autoFocus
        size="middle"
        prefix={<SearchOutlined />}
        placeholder={t("menus.iconSearch", { defaultValue: "Search icons" })}
        value={query}
        onChange={(event) => {
          setQuery(event.target.value);
          setLimit(PAGE);
        }}
      />
      <div className="fa-icon-picker-panel-toolbar">
        <Segmented
          size="small"
          value={prefix}
          onChange={(next) => {
            setPrefix(next as IconPrefix);
            setLimit(PAGE);
          }}
          options={[
            { label: "Remix", value: "ri" },
            { label: "Lucide", value: "lucide" },
          ]}
        />
        <span className="fa-icon-picker-meta">
          {ready
            ? t("menus.iconCount", {
                count: totalMatched,
                defaultValue: "{{count}} icons",
              })
            : null}
        </span>
      </div>
      {!ready ? (
        <div className="fa-icon-picker-loading">
          <Spin size="small" />
        </div>
      ) : names.length === 0 ? (
        <Empty
          image={Empty.PRESENTED_IMAGE_SIMPLE}
          description={t("menus.iconEmpty", { defaultValue: "No matching icons" })}
        />
      ) : (
        <>
          <div className="fa-icon-picker-grid" role="listbox" aria-label={t("menus.icon")}>
            {names.map((name) => {
              const id = `${prefix}:${name}`;
              const active = value === id;
              return (
                <button
                  key={id}
                  type="button"
                  role="option"
                  aria-selected={active}
                  className={`fa-icon-picker-cell${active ? " is-active" : ""}`}
                  title={id}
                  onClick={() => {
                    onChange?.(id);
                    setOpen(false);
                  }}
                >
                  <MenuIcon icon={id} width={18} height={18} />
                </button>
              );
            })}
          </div>
          {names.length < totalMatched ? (
            <Button
              type="link"
              size="small"
              className="fa-icon-picker-more"
              onClick={() => setLimit((n) => n + PAGE)}
            >
              {t("common.more", { defaultValue: "More" })}
            </Button>
          ) : null}
        </>
      )}
    </div>
  );

  return (
    <div className="fa-icon-picker">
      <Popover
        trigger="click"
        placement="bottomLeft"
        open={open}
        onOpenChange={setOpen}
        arrow={false}
        overlayClassName="fa-icon-picker-overlay"
        content={panel}
      >
        <button
          type="button"
          className={`fa-icon-picker-trigger${open ? " is-open" : ""}${value ? " has-value" : ""}`}
          aria-haspopup="dialog"
          aria-expanded={open}
        >
          <span className="fa-icon-picker-preview">
            {value ? (
              <MenuIcon icon={value} width={18} height={18} />
            ) : (
              <span className="fa-icon-picker-preview-empty" aria-hidden />
            )}
          </span>
          <span className="fa-icon-picker-label">
            {shortLabel ?? t("menus.iconSelect", { defaultValue: "Select icon" })}
          </span>
          <DownOutlined className="fa-icon-picker-caret" />
        </button>
      </Popover>
      {value ? (
        <button
          type="button"
          className="fa-icon-picker-clear"
          title={t("common.clear", { defaultValue: "Clear" })}
          aria-label={t("common.clear", { defaultValue: "Clear" })}
          onClick={(event) => {
            event.preventDefault();
            event.stopPropagation();
            onChange?.(null);
            setOpen(false);
          }}
        >
          <ClearOutlined />
        </button>
      ) : null}
    </div>
  );
}
