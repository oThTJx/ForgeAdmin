import { ReloadOutlined, SearchOutlined } from "@ant-design/icons";
import { adminQueryKeys } from "@/core/query/keys";
import { queryPolicy } from "@/core/query/policies";
import { useQueryErrorNotice } from "@/runtime/use-query-error-notice";
import { useQuery } from "@tanstack/react-query";
import { App, Button, Card, Form, Input, Select, Space, Table, Typography } from "antd";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import { AdminPage } from "@/ui/AdminPage";
import { adminApi } from "@/runtime/forge-client";

type Citation = {
  path: string;
  version: string;
  snippet: string;
  audience: string;
};

type SearchInput = {
  q: string;
  audience: "operator" | "customer";
};

export default function KbPage() {
  const { t } = useTranslation();
  const { message } = App.useApp();
  const [searchInput, setSearchInput] = useState<SearchInput>({
    q: "",
    audience: "operator",
  });
  const [rebuilding, setRebuilding] = useState(false);
  const [form] = Form.useForm();

  const statusQuery = useQuery({
    queryKey: adminQueryKeys.kb.status(),
    queryFn: adminApi.kb.status,
    ...queryPolicy.page,
  });
  const searchQuery = useQuery({
    queryKey: adminQueryKeys.kb.search(
      searchInput.q,
      searchInput.audience,
    ),
    queryFn: () =>
      adminApi.kb.search({
        q: searchInput.q,
        audience: searchInput.audience,
        limit: 20,
      }),
    ...queryPolicy.page,
  });
  const { refetch: refetchStatus } = statusQuery;
  const { refetch: refetchSearch } = searchQuery;
  const status = statusQuery.data ?? null;
  const citations = (searchQuery.data?.citations ?? []) as Citation[];
  useQueryErrorNotice(
    statusQuery.error ?? searchQuery.error,
    message.error,
  );

  const rebuild = async () => {
    setRebuilding(true);
    try {
      const res = await adminApi.kb.rebuild();
      message.success(t("kb.rebuilt", { count: res.document_count }));
      await Promise.all([refetchStatus(), refetchSearch()]);
    } catch (error) {
      message.error((error as Error).message || t("kb.rebuildFailed"));
    } finally {
      setRebuilding(false);
    }
  };

  const search = (values: SearchInput) => {
    const same =
      searchInput.q === values.q && searchInput.audience === values.audience;
    setSearchInput(values);
    if (same) void refetchSearch();
  };

  return (
    <AdminPage
      title={t("kb.title")}
      subtitle={t("kb.subtitle")}
      extra={
        <Button
          icon={<ReloadOutlined />}
          onClick={() => void rebuild()}
          loading={rebuilding}
          type="primary"
        >
          {t("kb.rebuild")}
        </Button>
      }
    >
      <Space orientation="vertical" size="large" style={{ width: "100%" }}>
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

        <Card className="fa-card fa-table-card">
          <Form
            form={form}
            layout="inline"
            requiredMark="optional"
            initialValues={{ audience: "operator", q: "" }}
            onFinish={search}
          >
          <Form.Item name="q">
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
            <Button
              htmlType="submit"
              icon={<SearchOutlined />}
              loading={searchQuery.isFetching}
            >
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
        </Card>
      </Space>
    </AdminPage>
  );
}
