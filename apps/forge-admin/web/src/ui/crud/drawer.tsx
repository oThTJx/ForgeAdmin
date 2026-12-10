import { Button, Form, Modal, Space, Table, type FormInstance } from "antd";
import type { ReactNode } from "react";
import { DIALOG_WIDTHS, isWideFormEditor } from "@/core/platform/dialogs";
import { columnLabel, formColumns, type ColumnDef, type CrudResource } from "@/core/resources/resource-registry";
import { EditorField } from "@/core/crud/fields";
import { renderCrudCell } from "@/core/crud/render-cell";
import { AdminState } from "@/ui/AdminState";
import { OverlayShell } from "@/ui/compact";

type Row = Record<string, unknown>;
type Mode = "create" | "edit";
type Translator = (key: string, vars?: Record<string, string | number>) => string;

function formExtra(column: ColumnDef, t: Translator): string | undefined {
  if (column.key === "allowed_entries") return t("users.entriesHelp");
  if (column.key === "password") return t("users.passwordRule");
  if (column.key === "component_key") return t("menus.componentKeyHint");
  if (column.key === "dept_ids") return t("roles.scopeDeptsHint");
  return undefined;
}

export function CrudFormFields({
  resource,
  mode,
  form,
  readOnly,
  t,
}: {
  resource: CrudResource;
  mode: Mode;
  form: FormInstance;
  readOnly: boolean;
  t: Translator;
}) {
  return (
    <Form form={form} layout="vertical" requiredMark="optional" disabled={readOnly}>
      <div className="fa-form-grid">
        {formColumns(resource, mode).map((column) => (
          <Form.Item
            key={column.key}
            name={column.key}
            label={columnLabel(column, t)}
            extra={formExtra(column, t)}
            rules={column.required ? [{ required: true }] : undefined}
            valuePropName={column.editor?.type === "switch" ? "checked" : "value"}
            className={isWideFormEditor(column) ? "fa-form-span" : undefined}
          >
            <EditorField column={column} />
          </Form.Item>
        ))}
      </div>
    </Form>
  );
}

export function CrudFormDrawer({
  compact,
  formSurface,
  open,
  title,
  width,
  saving,
  onClose,
  onSubmit,
  cancelLabel,
  saveLabel,
  children,
}: {
  compact: boolean;
  formSurface: "drawer" | "modal";
  open: boolean;
  title: string;
  width: number;
  saving: boolean;
  onClose: () => void;
  onSubmit: () => void;
  cancelLabel: string;
  saveLabel: string;
  children: ReactNode;
}) {
  if (compact || formSurface === "drawer") {
    return (
      <OverlayShell
        compact={compact}
        kind="form"
        title={title}
        open={open}
        onClose={onClose}
        width={width}
        forceRender
        footer={
          <>
            <Button onClick={onClose}>{cancelLabel}</Button>
            <Button type="primary" loading={saving} onClick={onSubmit}>
              {saveLabel}
            </Button>
          </>
        }
      >
        {children}
      </OverlayShell>
    );
  }
  return (
    <Modal
      title={title}
      width={width}
      open={open}
      forceRender
      okText={saveLabel}
      cancelText={cancelLabel}
      confirmLoading={saving}
      onOk={onSubmit}
      onCancel={onClose}
    >
      {children}
    </Modal>
  );
}

export function CrudRecycleDrawer({
  compact,
  open,
  onClose,
  title,
  loading,
  rows,
  columns,
  idField,
  relations,
  t,
  emptyTitle,
  emptyBody,
  operationsLabel,
  restoreLabel,
  purgeLabel,
  onRestore,
  onPurge,
}: {
  compact: boolean;
  open: boolean;
  onClose: () => void;
  title: string;
  loading: boolean;
  rows: Row[];
  columns: ColumnDef[];
  idField: string;
  relations: Record<string, Map<string, string>>;
  t: Translator;
  emptyTitle: string;
  emptyBody: string;
  operationsLabel: string;
  restoreLabel: string;
  purgeLabel: string;
  onRestore: (row: Row) => void;
  onPurge: (row: Row) => void;
}) {
  return (
    <OverlayShell
      compact={compact}
      kind="sheet"
      title={title}
      open={open}
      onClose={onClose}
      width={DIALOG_WIDTHS.tableDrawer}
    >
      <Table<Row>
        rowKey={(row) => String(row[idField])}
        size="small"
        loading={loading}
        dataSource={rows}
        pagination={false}
        locale={{
          emptyText: <AdminState title={emptyTitle} description={emptyBody} />,
        }}
      >
        {columns.slice(0, 4).map((column) => (
          <Table.Column
            key={column.key}
            dataIndex={column.key}
            title={columnLabel(column, t)}
            render={(_: unknown, row: Row) =>
              renderCrudCell(column, row, t, relations[column.key])
            }
          />
        ))}
        <Table.Column
          title={operationsLabel}
          width={200}
          render={(_: unknown, row: Row) => (
            <Space>
              <Button size="small" onClick={() => onRestore(row)}>
                {restoreLabel}
              </Button>
              <Button size="small" danger onClick={() => onPurge(row)}>
                {purgeLabel}
              </Button>
            </Space>
          )}
        />
      </Table>
    </OverlayShell>
  );
}
