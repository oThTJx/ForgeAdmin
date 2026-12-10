import { Space, Tag } from "antd";
import type { ReactNode } from "react";
import { formatBytes, formatDateTime, formatNumber } from "@/core/platform/format";
import { editorLabel, type ColumnDef } from "@/core/resources/resource-registry";
import { editorOptionIndex } from "@/core/crud/fields";

type Row = Record<string, unknown>;

export function renderCrudCell(
  column: ColumnDef,
  row: Row,
  t: (key: string, vars?: Record<string, string | number>) => string,
  relations: Map<string, string> | undefined,
): ReactNode {
  const value = column.display ? column.display(row) : row[column.key];
  if (value == null || value === "") return <span className="fa-muted">-</span>;

  switch (column.format) {
    case "status": {
      const option = editorOptionIndex(column.editor).get(String(value));
      const label = option
        ? editorLabel(option, t)
        : value === "active"
          ? t("common.enabled")
          : value === "disabled" || value === "inactive"
            ? t("common.disabled")
            : String(value);
      const color =
        value === "dir"
          ? "geekblue"
          : value === "menu"
            ? "blue"
            : value === "link"
              ? "purple"
              : value === "active"
                ? "green"
                : value === "disabled" || value === "inactive" || value === "lost"
                  ? "red"
                  : "default";
      return <Tag color={color}>{label}</Tag>;
    }
    case "boolean":
      return value ? <Tag color="green">{t("common.yes")}</Tag> : <Tag>{t("common.no")}</Tag>;
    case "password":
      return "••••••••";
    case "number":
      return formatNumber(Number(value));
    case "datetime":
      return formatDateTime(value as string | number);
    case "unix":
      return value ? formatDateTime(Number(value)) : "-";
    case "bytes":
      return formatBytes(Number(value));
    case "json":
      return <code className="fa-code">{JSON.stringify(value)}</code>;
    case "tags":
    case "array": {
      const list = Array.isArray(value) ? value : [value];
      return (
        <Space size={4} wrap>
          {list.map((item) => {
            const id = String(item);
            return (
              <Tag key={id} bordered={false}>
                {relations?.get(id) ?? id}
              </Tag>
            );
          })}
        </Space>
      );
    }
    default:
      if (relations && !Array.isArray(value)) {
        const label = relations.get(String(value));
        if (label) return label;
      }
      return Array.isArray(value) ? value.join(", ") : String(value);
  }
}
