import { EditOutlined } from "@ant-design/icons";
import { Button, Descriptions, Space, Table, Tag, Timeline, Typography } from "antd";
import { DIALOG_WIDTHS } from "@/core/platform/dialogs";
import { formatDateTime } from "@/core/platform/format";
import { type AuditRow } from "@/core/platform/types";
import { columnLabel, type ColumnDef } from "@/core/resources/resource-registry";
import { renderCrudCell } from "@/core/crud/render-cell";
import { AdminState } from "@/ui/AdminState";
import { OverlayShell } from "@/ui/compact";

type Row = Record<string, unknown>;
type Translator = (key: string, vars?: Record<string, string | number>) => string;

export type CrudDetailRelatedGroup = {
  name: string;
  label: string;
  rows: Row[];
  total: number;
  idField: string;
  columns: ColumnDef[];
};

export function CrudDetailDrawer({
  compact,
  open,
  onClose,
  title,
  loading,
  loadingLabel,
  row,
  columns,
  relations,
  related,
  audit,
  canReadAudit,
  allowEdit,
  onEdit,
  t,
  locale,
  editLabel,
  auditTitle,
  auditEmptyTitle,
  auditEmptyBody,
  noDataTitle,
  noDataBody,
}: {
  compact: boolean;
  open: boolean;
  onClose: () => void;
  title: string;
  loading: boolean;
  loadingLabel: string;
  row: Row | null;
  columns: ColumnDef[];
  relations: Record<string, Map<string, string>>;
  related: CrudDetailRelatedGroup[];
  audit: AuditRow[];
  canReadAudit: boolean;
  allowEdit: boolean;
  onEdit: (row: Row) => void;
  t: Translator;
  locale: "zh-CN" | "en-US";
  editLabel: string;
  auditTitle: string;
  auditEmptyTitle: string;
  auditEmptyBody: string;
  noDataTitle: string;
  noDataBody: string;
}) {
  return (
    <OverlayShell
      compact={compact}
      kind="detail"
      title={title}
      width={DIALOG_WIDTHS.detailDrawer}
      open={open}
      onClose={onClose}
      footer={
        allowEdit && row ? (
          <Button type="primary" icon={<EditOutlined />} onClick={() => onEdit(row)}>
            {editLabel}
          </Button>
        ) : undefined
      }
    >
      {loading ? <Typography.Text type="secondary">{loadingLabel}</Typography.Text> : null}
      {row ? (
        <Space orientation="vertical" size={24} style={{ width: "100%" }}>
          <Descriptions bordered column={1} size="small">
            {columns
              .filter((column) => column.format !== "password")
              .map((column) => (
                <Descriptions.Item key={column.key} label={columnLabel(column, t)}>
                  {renderCrudCell(column, row, t, relations[column.key])}
                </Descriptions.Item>
              ))}
          </Descriptions>
          {related.map((group) => (
            <section key={group.name}>
              <Typography.Title level={5}>
                {group.label} · {group.total}
              </Typography.Title>
              <Table<Row>
                size="small"
                rowKey={(relatedRow) => String(relatedRow[group.idField])}
                dataSource={group.rows}
                pagination={false}
                columns={group.columns.map((column) => ({
                  title: columnLabel(column, t),
                  dataIndex: column.key,
                  render: (_value: unknown, relatedRow: Row) =>
                    renderCrudCell(column, relatedRow, t, undefined),
                }))}
                locale={{
                  emptyText: (
                    <AdminState title={noDataTitle} description={noDataBody} />
                  ),
                }}
              />
            </section>
          ))}
          {canReadAudit ? (
            <section>
              <Typography.Title level={5}>{auditTitle}</Typography.Title>
              {audit.length ? (
                <Timeline
                  items={audit.map((entry) => ({
                    children: (
                      <Space orientation="vertical" size={2}>
                        <span>
                          <Tag color="processing">{entry.action}</Tag>
                          {formatDateTime(entry.at, locale)}
                        </span>
                        <Typography.Text type="secondary">
                          {entry.actor_user_id ?? "-"}
                        </Typography.Text>
                      </Space>
                    ),
                  }))}
                />
              ) : (
                <AdminState title={auditEmptyTitle} description={auditEmptyBody} />
              )}
            </section>
          ) : null}
        </Space>
      ) : null}
    </OverlayShell>
  );
}
