import { Checkbox, Spin } from "antd";
import type { ReactNode } from "react";
import { ListSurfacePending } from "../../shell/list-surface";

export type ResourceCardField = {
  key: string;
  label: ReactNode;
  value: ReactNode;
  role?: "title" | "meta" | "field";
};

export function ResourceListBody<Row extends Record<string, unknown>>({
  rowKey,
  rows,
  loading,
  empty,
  fieldsForRow,
  actionsForRow,
  selectable,
  selectedKeys = [],
  onSelectChange,
  batchBar,
  pendingRows = 10,
}: {
  rowKey: (row: Row) => string;
  rows: Row[];
  loading?: boolean;
  empty?: ReactNode;
  fieldsForRow: (row: Row) => ResourceCardField[];
  actionsForRow?: (row: Row) => ReactNode;
  selectable?: boolean;
  selectedKeys?: string[];
  onSelectChange?: (keys: string[]) => void;
  batchBar?: ReactNode;
  /** Reserved body rows while the first page is in flight. */
  pendingRows?: number;
}): ReactNode {
  const selected = new Set(selectedKeys);

  const toggle = (key: string, checked: boolean) => {
    if (!onSelectChange) return;
    const next = new Set(selected);
    if (checked) next.add(key);
    else next.delete(key);
    onSelectChange([...next]);
  };

  return (
    <div className="fa-resource-list" style={{ ["--fa-table-slot-rows" as string]: String(pendingRows) }}>
      <Spin spinning={Boolean(loading) && rows.length > 0}>
        {rows.length === 0 ? (
          loading ? <ListSurfacePending rows={pendingRows} /> : (empty ?? null)
        ) : (
          <div className="fa-resource-list-cards">
            {rows.map((row) => {
              const key = rowKey(row);
              const fields = fieldsForRow(row);
              const title = fields.find((field) => field.role === "title") ?? fields[0];
              const meta = fields.filter((field) => field.role === "meta");
              const rest = fields.filter(
                (field) => field.key !== title?.key && field.role !== "meta",
              );
              const actions = actionsForRow?.(row);
              return (
                <article key={key} className="fa-resource-card">
                  {selectable ? (
                    <Checkbox
                      checked={selected.has(key)}
                      onChange={(event) => toggle(key, event.target.checked)}
                      aria-label={String(title?.label ?? key)}
                    />
                  ) : (
                    <span />
                  )}
                  <div className="fa-resource-card-main">
                    {title ? <div className="fa-resource-card-title">{title.value}</div> : null}
                    {meta.map((field) => (
                      <div key={field.key} className="fa-resource-card-meta">
                        {field.value}
                      </div>
                    ))}
                    {rest.length ? (
                      <dl className="fa-resource-card-fields">
                        {rest.map((field) => (
                          <div key={field.key} className="fa-resource-card-field">
                            <dt>{field.label}</dt>
                            <dd>{field.value}</dd>
                          </div>
                        ))}
                      </dl>
                    ) : null}
                  </div>
                  {actions ? <div className="fa-resource-card-actions">{actions}</div> : null}
                </article>
              );
            })}
          </div>
        )}
      </Spin>
      {selectable && selectedKeys.length && batchBar ? (
        <div className="fa-batch-bar">{batchBar}</div>
      ) : null}
    </div>
  );
}
