import { DownloadOutlined, ReloadOutlined, SearchOutlined } from "@ant-design/icons";
import { type AuditQuery } from "@/core/http/admin-api";
import { downloadBlob } from "@/core/platform/browser";
import { formatDateTime } from "@/core/platform/format";
import { permissionParts } from "@/core/platform/permissions";
import { useTranslator } from "@/core/platform/i18n/use-translator";
import { type AuditRow } from "@/core/platform/types";
import { listSchemaResourceIds } from "@/core/resources/capabilities";
import { adminQueryKeys } from "@/core/query/keys";
import { AsyncSelectField } from "@/core/crud/fields";
import { USER_SELECT_EDITOR } from "@/core/crud/presets";
import { useAsyncLabels } from "@/core/crud/use-async-labels";
import { App, Button, Form, Select, Space, Table, Tag, Typography } from "antd";
import { useCallback, useState } from "react";
import { useTranslation } from "react-i18next";
import { AdminPage } from "@/ui/AdminPage";
import { AdminState } from "@/ui/AdminState";
import { adminApi } from "@/runtime/forge-client";
import { ListSurfacePending } from "@/ui/list-surface";
import { tableLoading } from "@/runtime/table-loading";
import { useAsyncResource } from "@/runtime/use-async-resource";

const PAGE_SIZE = 50;

export default function AuditPage() {
  const { t, i18n } = useTranslation();
  const { message } = App.useApp();
  const [page, setPage] = useState(1);
  const [pageSize, setPageSize] = useState(PAGE_SIZE);
  const [appliedFilters, setAppliedFilters] = useState<AuditQuery>({});
  const [filterVersion, setFilterVersion] = useState(0);
  const [form] = Form.useForm<AuditQuery>();
  const tr = useTranslator();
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
    adminQueryKeys.audit.list({
      page,
      pageSize,
      filters: appliedFilters,
      version: filterVersion,
    }),
    useCallback(
      () =>
        adminApi.audit({
          ...appliedFilters,
          page,
          pageSize,
        }),
      [appliedFilters, page, pageSize],
    ),
    { data: [] as AuditRow[], total: 0 },
    { onError: (text) => message.error(text) },
  );
  const rows = resource.data.data ?? [];
  const total = resource.data.total ?? rows.length;
  const hasRows = rows.length > 0;
  const actorLabels = useAsyncLabels(
    USER_SELECT_EDITOR,
    rows
      .map((row) => row.actor_user_id)
      .filter((value): value is string => Boolean(value)),
  );

  const applyQuery = () => {
    setAppliedFilters(form.getFieldsValue());
    setPage(1);
    setFilterVersion((version) => version + 1);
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
          requiredMark="optional"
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
            <AsyncSelectField editor={USER_SELECT_EDITOR} />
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
          className="fa-protable"
          rowKey="id"
          loading={tableLoading(
            resource.loading,
            resource.initialLoading && !hasRows,
          )}
          dataSource={rows}
          scroll={{ x: "max-content" }}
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
            {
              title: t("audit.actor"),
              dataIndex: "actor_user_id",
              ellipsis: true,
              render: (value?: string | null) =>
                value ? actorLabels.get(value) ?? value : "-",
            },
          ]}
          locale={{
            emptyText:
              resource.initialLoading && !hasRows ? (
                <ListSurfacePending />
              ) : resource.error ? (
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
          }}
        />
      </div>
    </AdminPage>
  );
}
