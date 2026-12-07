import { ReloadOutlined, SearchOutlined } from "@ant-design/icons";
import { App, Button, Form, Input, Select, Space, Table, Typography } from "antd";
import { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { AdminPage } from "../../../components/AdminPage";
import { adminApi } from "../../../forge-client";

type KbStatus = {
  enabled: boolean;
  tool: string;
  index: string;
  index_exists: boolean;
  document_count: number;
  last_rebuild_at: number | null;
  last_error: string | null;
};

type Citation = {
  path: string;
  version: string;
  snippet: string;
  audience: string;
};

export function KbPage() {
  const { t } = useTranslation();
  const { message } = App.useApp();
  const [status, setStatus] = useState<KbStatus | null>(null);
  const [citations, setCitations] = useState<Citation[]>([]);
  const [busy, setBusy] = useState(false);
  const [form] = Form.useForm();

  const loadStatus = useCallback(async () => {
    try {
      const body = await adminApi.kb.status();
      setStatus(body);
    } catch (error) {
      message.error((error as Error).message || t("kb.loadFailed"));
    }
  }, [message, t]);

  useEffect(() => {
    void loadStatus();
  }, [loadStatus]);

  const rebuild = async () => {
    setBusy(true);
    try {
      const res = await adminApi.kb.rebuild();
      message.success(t("kb.rebuilt", { count: res.document_count }));
      await loadStatus();
    } catch (error) {
      message.error((error as Error).message || t("kb.rebuildFailed"));
    } finally {
      setBusy(false);
    }
  };

  const search = async (values: {
    q: string;
    audience: "operator" | "customer";
  }) => {
    setBusy(true);
    try {
      const body = await adminApi.kb.search({
        q: values.q,
        audience: values.audience,
        limit: 20,
      });
      setCitations(body.citations || []);
    } catch (error) {
      message.error((error as Error).message || t("kb.searchFailed"));
    } finally {
      setBusy(false);
    }
  };

  return (
    <AdminPage
      title={t("kb.title")}
      subtitle={t("kb.subtitle")}
      extra={
        <Button
          icon={<ReloadOutlined />}
          onClick={() => void rebuild()}
          loading={busy}
          type="primary"
        >
          {t("kb.rebuild")}
        </Button>
      }
    >
      <Space direction="vertical" size="large" style={{ width: "100%" }}>
        <Typography.Paragraph type="secondary" style={{ marginBottom: 0 }}>
          {status
            ? t("kb.statusLine", {
                enabled: status.enabled ? t("kb.on") : t("kb.off"),
                count: status.document_count,
                index: status.index,
                exists: status.index_exists
                  ? t("kb.indexPresent")
                  : t("kb.indexMissing"),
              })
            : t("kb.loading")}
        </Typography.Paragraph>
        {status?.last_error ? (
          <Typography.Text type="danger">{status.last_error}</Typography.Text>
        ) : null}

        <Form
          form={form}
          layout="inline"
          initialValues={{ audience: "operator", q: "" }}
          onFinish={(v) => void search(v)}
        >
          <Form.Item
            name="q"
            rules={[{ required: true, message: t("kb.queryRequired") }]}
          >
            <Input
              placeholder={t("kb.queryPlaceholder")}
              style={{ width: 280 }}
              allowClear
            />
          </Form.Item>
          <Form.Item name="audience">
            <Select
              style={{ width: 140 }}
              options={[
                { value: "operator", label: t("kb.audienceOperator") },
                { value: "customer", label: t("kb.audienceCustomer") },
              ]}
            />
          </Form.Item>
          <Form.Item>
            <Button htmlType="submit" icon={<SearchOutlined />} loading={busy}>
              {t("kb.search")}
            </Button>
          </Form.Item>
        </Form>

        <Table
          rowKey={(r) => `${r.path}:${r.version}`}
          dataSource={citations}
          pagination={false}
          locale={{ emptyText: t("kb.empty") }}
          columns={[
            { title: t("kb.path"), dataIndex: "path", width: 260 },
            { title: t("kb.audience"), dataIndex: "audience", width: 110 },
            { title: t("kb.snippet"), dataIndex: "snippet" },
            {
              title: t("kb.version"),
              dataIndex: "version",
              width: 120,
              render: (v: string) => (
                <Typography.Text code ellipsis style={{ maxWidth: 100 }}>
                  {v.slice(0, 8)}
                </Typography.Text>
              ),
            },
          ]}
        />
      </Space>
    </AdminPage>
  );
}
