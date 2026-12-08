import { ClearOutlined, SearchOutlined } from "@ant-design/icons";
import { Button, Empty, Input, Segmented, Space, Spin } from "antd";
import { useEffect, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import {
  availableIcons,
  ensureIconCollections,
  type IconPrefix,
} from "./icon-collections";
import { MenuIcon } from "./icon";

const PAGE = 120;

export type IconPickerProps = {
  value?: string | null;
  onChange?: (value: string | null) => void;
};

export function IconPicker({ value, onChange }: IconPickerProps) {
  const { t } = useTranslation();
  const [prefix, setPrefix] = useState<IconPrefix>(
    value?.startsWith("lucide:") ? "lucide" : "ri",
  );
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

  const names = useMemo(() => {
    if (!ready) return [];
    const all = availableIcons(prefix);
    const needle = query.trim().toLowerCase();
    const filtered = needle
      ? all.filter((name) => name.includes(needle))
      : all;
    return filtered.slice(0, limit);
  }, [limit, prefix, query, ready]);

  return (
    <div className="fa-icon-picker">
      <Space wrap style={{ marginBottom: 8 }}>
        <Segmented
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
        <Input
          allowClear
          prefix={<SearchOutlined />}
          placeholder={t("menus.iconSearch", { defaultValue: "Search icons" })}
          value={query}
          onChange={(event) => {
            setQuery(event.target.value);
            setLimit(PAGE);
          }}
          style={{ width: 220 }}
        />
        {value ? (
          <Button
            icon={<ClearOutlined />}
            onClick={() => onChange?.(null)}
          >
            {t("common.clear", { defaultValue: "Clear" })}
          </Button>
        ) : null}
        {value ? (
          <span className="fa-icon-picker-current">
            <MenuIcon icon={value} width={18} height={18} />
            <code>{value}</code>
          </span>
        ) : null}
      </Space>
      {!ready ? (
        <Spin />
      ) : names.length === 0 ? (
        <Empty image={Empty.PRESENTED_IMAGE_SIMPLE} />
      ) : (
        <>
          <div className="fa-icon-picker-grid">
            {names.map((name) => {
              const id = `${prefix}:${name}`;
              return (
                <button
                  key={id}
                  type="button"
                  className={`fa-icon-picker-cell${value === id ? " is-active" : ""}`}
                  title={id}
                  onClick={() => onChange?.(id)}
                >
                  <MenuIcon icon={id} width={18} height={18} />
                </button>
              );
            })}
          </div>
          {names.length >= limit ? (
            <Button
              type="link"
              onClick={() => setLimit((n) => n + PAGE)}
              style={{ paddingInline: 0, marginTop: 8 }}
            >
              {t("common.more", { defaultValue: "More" })}
            </Button>
          ) : null}
        </>
      )}
    </div>
  );
}
