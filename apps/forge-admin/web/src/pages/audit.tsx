import { DownloadOutlined, ReloadOutlined, SearchOutlined } from "@ant-design/icons";
import {
  auditRowsToCsv,
  downloadText,
  formatDateTime,
  listSchemaResourceIds,
  permissionParts,
  type AuditQuery,
  type AuditRow,
} from "@/admin";
import { App, Button, Form, Input, Select, Space, Table, Tag, Typography } from "antd";
import { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { AdminPage } from "../components/AdminPage";
import { AdminState } from "../components/AdminState";
import { adminApi } from "../forge-client";

export function AuditPage() {
  const { t, i18n } = useTranslation();
  const { message } = App.useApp();
  const [rows, setRows] = useState<AuditRow[]>([]);
  const [loading, setLoading] = useState(false);
  const [loadError, setLoadError] = useState<string | null>(null);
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
  ].map((action) => ({
    value: action,
    label: t(`audit.actionValues.${action}`, { defaultValue: action }),
  }));

  const load = useCallback(
    async (query?: AuditQuery) => {
      setLoading(true);
      try {
        const body = await adminApi.audit({ limit: 500, ...query });
        setRows(body.data ?? []);
        setLoadError(null);
      } catch (error) {
        setLoadError((error as Error).message);
        message.error((error as Error).message);
      } finally {
        setLoading(false);
      }
    },
    [message],
  );

  useEffect(() => {
    void load();
  }, [load]);

  const exportCsv = () => {
    downloadText(auditRowsToCsv(rows), "audit.csv", "text/csv;charset=utf-8");
    message.success(t("common.saved"));
  };

  const exportJson = () => {
    downloadText(JSON.stringify(rows, null, 2), "audit.json", "application/json;charset=utf-8");
    message.success(t("common.saved"));
  };

  return (
    <AdminPage
      title={t("audit.title")}
      subtitle={t("audit.limitReached", { count: 500 })}
      extra={
        <Space wrap>
          <Button
            icon={<ReloadOutlined />}
            loading={loading}
            onClick={() => void load(form.getFieldsValue())}
          >
            {t("common.refresh")}
          </Button>
          <Button icon={<DownloadOutlined />} onClick={exportCsv}>
            {t("audit.exportCsv")}
          </Button>
          <Button icon={<DownloadOutlined />} onClick={exportJson}>
            {t("audit.exportJson")}
          </Button>
        </Space>
      }
    >
      <div className="fa-card fa-filter-card">
        <Form<AuditQuery>
          form={form}
          layout="inline"
          onFinish={(values) => void load(values)}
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
                  void load();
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
          loading={loading}
          dataSource={rows}
          scroll={rows.length ? { x: 960 } : undefined}
          expandable={{
            expandedRowRender: (row) => (
              <pre className="fa-code-block">
                {JSON.stringify({ before: row.before, after: row.after }, null, 2)}
              </pre>
            ),
          }}
          pagination={{ pageSize: 20, showSizeChanger: true }}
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
            emptyText: loadError ? (
              <AdminState
                tone="error"
                title={t("common.loadFailed")}
                description={loadError}
                action={
                  <Button onClick={() => void load(form.getFieldsValue())}>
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
