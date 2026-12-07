import { DownloadOutlined, ReloadOutlined, SearchOutlined } from "@ant-design/icons";
import {
  downloadBlob,
  formatDateTime,
  listSchemaResourceIds,
  permissionParts,
  type AuditQuery,
  type AuditRow,
} from "@/admin";
import { App, Button, Form, Input, Select, Space, Table, Tag, Typography } from "antd";
import { useCallback, useState } from "react";
import { useTranslation } from "react-i18next";
import { AdminPage } from "../components/AdminPage";
import { AdminState } from "../components/AdminState";
import { adminApi } from "../forge-client";
import {
  listSurfaceBodyScrollY,
  listSurfaceEmptyText,
  listSurfaceSlotStyle,
} from "../shell/list-surface";
import { tableLoading } from "../shell/table-loading";
import { useAsyncResource } from "../shell/use-async-resource";

const PAGE_SIZE = 50;

export function AuditPage() {
  const { t, i18n } = useTranslation();
  const { message } = App.useApp();
  const [page, setPage] = useState(1);
  const [pageSize, setPageSize] = useState(PAGE_SIZE);
  const [form] = Form.useForm<AuditQuery>();
  const tr = t as unknown as (key: string, vars?: Record<string, string | number>) => string;
  const resourceOptions = listSchemaResourceIds().map((resource) => ({
    value: resource,
    label: permissionParts(`${resource}.access`, tr).group,
  }));
  const actionOptions = [
    "create",
    "update",
    "delete",
    "restore",
    "purge",
    "import",
    "export",
    "save",
    "reset_password",
  ].map((action) => ({
    value: action,
    label: t(`audit.actionValues.${action}`, { defaultValue: action }),
  }));

  const resource = useAsyncResource(
    useCallback(
      () =>
        adminApi.audit({
          ...form.getFieldsValue(),
          limit: pageSize,
          offset: (page - 1) * pageSize,
        }),
      [form, page, pageSize],
    ),
    { data: [] as AuditRow[], total: 0 },
    { onError: (text) => message.error(text) },
  );
  const rows = resource.data.data ?? [];
  const total = resource.data.total ?? rows.length;
  const hasRows = rows.length > 0;

  // A new page changes the loader identity and reloads by itself; the same page
  // needs an explicit refetch after filters change.
  const applyQuery = () => {
    if (page === 1) void resource.reload();
    else setPage(1);
  };

  const exportFile = async (format: "csv" | "json") => {
    try {
      const blob = await adminApi.auditExport({
        ...form.getFieldsValue(),
        format,
      });
      downloadBlob(blob, `audit.${format}`);
      message.success(t("common.saved"));
    } catch (error) {
      message.error((error as Error).message);
    }
  };

  return (
    <AdminPage
      title={t("audit.title")}
      subtitle={
        resource.initialLoading ? (
          <span className="fa-sk-subtitle" aria-hidden />
        ) : (
          t("audit.serverPaged", { total, defaultValue: `Server-paged · ${total} rows` })
        )
      }
      extra={
        <Space wrap>
          <Button
            icon={<ReloadOutlined />}
            loading={resource.loading}
            onClick={() => void resource.reload()}
          >
            {t("common.refresh")}
          </Button>
          <Button icon={<DownloadOutlined />} onClick={() => void exportFile("csv")}>
            {t("audit.exportCsv")}
          </Button>
          <Button icon={<DownloadOutlined />} onClick={() => void exportFile("json")}>
            {t("audit.exportJson")}
          </Button>
        </Space>
      }
    >
      <div className="fa-card fa-filter-card">
        <Form<AuditQuery>
          form={form}
          layout="inline"
          onFinish={() => {
            applyQuery();
          }}
          className="fa-filter-form"
        >
          <Form.Item name="resource_id" label={t("audit.resource")}>
            <Select
              allowClear
              showSearch
              optionFilterProp="label"
              options={resourceOptions}
              placeholder={t("audit.allResources")}
            />
          </Form.Item>
          <Form.Item name="action" label={t("audit.action")}>
            <Select
              allowClear
              options={actionOptions}
              placeholder={t("audit.allActions")}
            />
          </Form.Item>
          <Form.Item name="actor_user_id" label={t("audit.actor")}>
            <Input allowClear />
          </Form.Item>
          <Form.Item>
            <Space>
              <Button
                onClick={() => {
                  form.resetFields();
                  applyQuery();
                }}
              >
                {t("common.reset")}
              </Button>
              <Button type="primary" htmlType="submit" icon={<SearchOutlined />}>
                {t("common.searchAction")}
              </Button>
            </Space>
          </Form.Item>
        </Form>
      </div>
      <div className="fa-card fa-table-card">
        <Table<AuditRow>
          className="fa-protable fa-table-scroll-x"
          rowKey="id"
          loading={tableLoading(resource.loading, hasRows)}
          dataSource={rows}
          style={listSurfaceSlotStyle(pageSize)}
          scroll={{ x: "max-content", y: listSurfaceBodyScrollY(pageSize) }}
          expandable={{
            expandedRowRender: (row) => (
              <pre className="fa-code-block">
                {JSON.stringify({ before: row.before, after: row.after }, null, 2)}
              </pre>
            ),
          }}
          pagination={{
            current: page,
            pageSize,
            total,
            showSizeChanger: true,
            onChange: (next, size) => {
              setPage(next);
              setPageSize(size);
            },
          }}
          columns={[
            {
              title: t("common.time"),
              dataIndex: "at",
              width: 190,
              render: (value: string | number) =>
                formatDateTime(value, i18n.language as "zh-CN" | "en-US"),
            },
            {
              title: t("audit.resource"),
              dataIndex: "resource_id",
              render: (value: string) => <Tag color="blue">{value}</Tag>,
            },
            {
              title: t("audit.action"),
              dataIndex: "action",
              render: (value: string) => <Tag color="processing">{value}</Tag>,
            },
            {
              title: t("audit.record"),
              dataIndex: "record_id",
              ellipsis: true,
              render: (value?: string) => (
                <Typography.Text code>{value ?? "-"}</Typography.Text>
              ),
            },
            { title: t("audit.actor"), dataIndex: "actor_user_id", ellipsis: true },
            { title: "ID", dataIndex: "id", ellipsis: true, responsive: ["lg"] },
          ]}
          locale={{
            emptyText: listSurfaceEmptyText({
              pending: resource.initialLoading && !hasRows,
              rows: pageSize,
              content: resource.error ? (
                <AdminState
                  tone="error"
                  title={t("common.loadFailed")}
                  description={resource.error}
                  action={
                    <Button onClick={() => void resource.reload()}>
                      {t("common.retry")}
                    </Button>
                  }
                />
              ) : (
                <AdminState
                  title={t("states.noAuditTitle")}
                  description={t("states.noAuditBody")}
                />
              ),
            }),
          }}
        />
      </div>
    </AdminPage>
  );
}
