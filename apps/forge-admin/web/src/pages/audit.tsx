import { DownloadOutlined, ReloadOutlined, SearchOutlined } from "@ant-design/icons";
import {
  auditRowsToCsv,
  downloadText,
  formatDateTime,
  type AuditQuery,
  type AuditRow,
} from "@forge/admin-core";
import { PageContainer } from "@ant-design/pro-components";
import { App, Button, Card, Form, Input, Table, Tag, Typography } from "antd";
import { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { adminApi } from "../forge-client";

export function AuditPage() {
  const { t, i18n } = useTranslation();
  const { message } = App.useApp();
  const [rows, setRows] = useState<AuditRow[]>([]);
  const [loading, setLoading] = useState(false);
  const [form] = Form.useForm<AuditQuery>();

  const load = useCallback(
    async (query?: AuditQuery) => {
      setLoading(true);
      try {
        const body = await adminApi.audit({ limit: 500, ...query });
        setRows(body.data ?? []);
      } catch (error) {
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
    <PageContainer
      header={{
        title: t("audit.title"),
        subTitle: t("audit.limitReached", { count: 500 }),
        extra: [
          <Button key="refresh" icon={<ReloadOutlined />} loading={loading} onClick={() => void load(form.getFieldsValue())}>
            {t("common.refresh")}
          </Button>,
          <Button key="csv" icon={<DownloadOutlined />} onClick={exportCsv}>
            {t("audit.exportCsv")}
          </Button>,
          <Button key="json" icon={<DownloadOutlined />} onClick={exportJson}>
            {t("audit.exportJson")}
          </Button>,
        ],
      }}
    >
      <Card variant="borderless" className="fa-card" style={{ marginBottom: 16 }}>
        <Form<AuditQuery>
          form={form}
          layout="inline"
          onFinish={(values) => void load(values)}
          className="fa-filter-form"
        >
          <Form.Item name="resource_id" label={t("audit.resource")}>
            <Input allowClear placeholder="orders / users" />
          </Form.Item>
          <Form.Item name="action" label={t("audit.action")}>
            <Input allowClear placeholder="create / update" />
          </Form.Item>
          <Form.Item name="actor_user_id" label={t("audit.actor")}>
            <Input allowClear />
          </Form.Item>
          <Form.Item>
            <Button type="primary" htmlType="submit" icon={<SearchOutlined />}>
              {t("common.search")}
            </Button>
          </Form.Item>
        </Form>
      </Card>
      <Card variant="borderless" className="fa-card">
        <Table<AuditRow>
          rowKey="id"
          loading={loading}
          dataSource={rows}
          scroll={{ x: 960 }}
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
              render: (value: string | number) => formatDateTime(value, i18n.language as "zh-CN" | "en-US"),
            },
            { title: t("audit.resource"), dataIndex: "resource_id", render: (value: string) => <Tag color="blue">{value}</Tag> },
            { title: t("audit.action"), dataIndex: "action", render: (value: string) => <Tag color="purple">{value}</Tag> },
            {
              title: t("audit.record"),
              dataIndex: "record_id",
              ellipsis: true,
              render: (value?: string) => <Typography.Text code>{value ?? "-"}</Typography.Text>,
            },
            { title: t("audit.actor"), dataIndex: "actor_user_id", ellipsis: true },
            { title: "ID", dataIndex: "id", ellipsis: true, responsive: ["lg"] },
          ]}
          locale={{ emptyText: t("common.noData") }}
        />
      </Card>
    </PageContainer>
  );
}
