import { EyeOutlined, SettingOutlined } from "@ant-design/icons";
import { Button, Checkbox, Dropdown, Input, Modal, Popover, Space, message } from "antd";
import type { MenuProps } from "antd";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import { useListViews } from "./list-views";

export type { ListViewColumn } from "./list-views";
type ViewsApi = ReturnType<typeof useListViews>;


export function ListViewBar({
  api,
  onApply,
  onReset,
}: {
  api: ViewsApi;
  onApply?: (filters: Record<string, string | number | boolean>) => void;
  onReset?: () => void;
}) {
  const { t } = useTranslation();
  const [saveOpen, setSaveOpen] = useState(false);
  const [name, setName] = useState("");

  const toggle = (key: string, checked: boolean) => {
    const next = checked
      ? [...api.visible, key]
      : api.visible.filter((k) => k !== key);
    // Keep the original column order regardless of toggle order.
    const ordered = api.columns.map((c) => c.key).filter((k) => next.includes(k));
    api.setVisible(ordered);
  };

  const items: MenuProps["items"] = [
    ...api.views.map((view) => ({ key: `view:${view.id}`, label: view.name })),
    ...(api.views.length ? [{ type: "divider" as const }] : []),
    { key: "save", label: t("listViews.save") },
    { key: "reset", label: t("listViews.reset") },
    ...(api.views.length
      ? ([
          { type: "divider" as const },
          {
            key: "delete",
            label: t("listViews.delete"),
            children: api.views.map((view) => ({
              key: `del:${view.id}`,
              label: view.name,
            })),
          },
        ] satisfies MenuProps["items"])
      : []),
  ];

  const onMenuClick: MenuProps["onClick"] = ({ key }) => {
    if (key === "save") {
      setName("");
      setSaveOpen(true);
      return;
    }
    if (key === "reset") {
      api.reset();
      onReset?.();
      return;
    }
    if (key.startsWith("view:")) {
      const view = api.views.find((v) => v.id === key.slice(5));
      if (view) {
        api.applyView(view);
        onApply?.(view.filters);
      }
      return;
    }
    if (key.startsWith("del:")) {
      api.deleteView(key.slice(4));
    }
  };

  return (
    <Space size={8}>
      <Popover
        trigger="click"
        placement="bottomRight"
        title={t("listViews.columns")}
        content={
          <Space direction="vertical" size={4}>
            {api.columns.map((column) => {
              const checked = api.visible.includes(column.key);
              const last = checked && api.visible.length === 1;
              return (
                <Checkbox
                  key={column.key}
                  checked={checked}
                  disabled={last}
                  onChange={(e) => toggle(column.key, e.target.checked)}
                >
                  {column.label}
                </Checkbox>
              );
            })}
          </Space>
        }
      >
        <Button size="small" icon={<SettingOutlined />}>
          {t("listViews.columns")}
        </Button>
      </Popover>
      <Dropdown menu={{ items, onClick: onMenuClick }} trigger={["click"]}>
        <Button size="small" icon={<EyeOutlined />}>
          {t("listViews.views")}
        </Button>
      </Dropdown>
      <Modal
        title={t("listViews.saveTitle")}
        open={saveOpen}
        okText={t("common.save")}
        cancelText={t("common.cancel")}
        onCancel={() => setSaveOpen(false)}
        onOk={() => {
          if (!name.trim()) return;
          api.saveView(name);
          setSaveOpen(false);
          message.success(t("listViews.saved"));
        }}
      >
        <Input
          value={name}
          autoFocus
          placeholder={t("listViews.namePlaceholder")}
          onChange={(e) => setName(e.target.value)}
        />
      </Modal>
    </Space>
  );
}
