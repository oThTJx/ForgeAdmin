import { ReloadOutlined } from "@ant-design/icons";
import { adminQueryKeys } from "@/core/query/keys";
import { queryPolicy } from "@/core/query/policies";
import { useQueryErrorNotice } from "@/runtime/use-query-error-notice";
import { useQuery } from "@tanstack/react-query";
import { App, Button, Space, Table, Tag, Typography } from "antd";
import { useCallback } from "react";
import { useTranslation } from "react-i18next";
import { AdminPage } from "@/ui/AdminPage";
import { adminApi } from "@/runtime/forge-client";

type McpTool = {
  name: string;
  description?: string;
};

type McpCall = {
  at: number;
  actor_user_id?: string | null;
  tool: string;
  resource?: string | null;
  decision: string;
  client_ip?: string | null;
};

export default function McpPage() {
  const { t } = useTranslation();
  const { message } = App.useApp();
  const toolsQuery = useQuery({
    queryKey: adminQueryKeys.mcp.tools(),
    queryFn: adminApi.mcp.tools,
    ...queryPolicy.reference,
  });
  const auditQuery = useQuery({
    queryKey: adminQueryKeys.mcp.audit(),
    queryFn: () => adminApi.mcp.audit({ page: 1, pageSize: 50 }),
    ...queryPolicy.page,
  });
  const { refetch: refetchTools } = toolsQuery;
  const { refetch: refetchAudit } = auditQuery;
  const busy = toolsQuery.isFetching || auditQuery.isFetching;
  const reload = useCallback(async () => {
    await Promise.all([refetchTools(), refetchAudit()]);
  }, [refetchAudit, refetchTools]);
  const tools = (toolsQuery.data?.tools ?? []) as McpTool[];
  const allowlist = toolsQuery.data?.allowlist ?? [];
  const calls = (auditQuery.data?.data ?? []) as McpCall[];
  useQueryErrorNotice(
    toolsQuery.error ?? auditQuery.error,
    message.error,
  );

  return (
    <AdminPage
      title={t("mcp.title")}
      subtitle={t("mcp.subtitle")}
      extra={
        <Button icon={<ReloadOutlined />} onClick={() => void reload()} loading={busy}>
          {t("mcp.refresh")}
        </Button>
      }
    >
      <Space orientation="vertical" size="large" style={{ width: "100%" }}>
        <div>
          <Typography.Title level={5}>{t("mcp.allowlist")}</Typography.Title>
          <Space wrap>
            {allowlist.map((name) => (
              <Tag key={name}>{name}</Tag>
            ))}
          </Space>
        </div>

        <div>
          <Typography.Title level={5}>{t("mcp.tools")}</Typography.Title>
          <Table
            rowKey="name"
            dataSource={tools}
            pagination={false}
            loading={busy}
            columns={[
              { title: t("mcp.tool"), dataIndex: "name", width: 240 },
              { title: t("mcp.description"), dataIndex: "description" },
            ]}
          />
        </div>

        <div>
          <Typography.Title level={5}>{t("mcp.recent")}</Typography.Title>
          <Table
            rowKey={(r) => `${r.at}:${r.tool}:${r.actor_user_id || ""}`}
            dataSource={calls}
            pagination={false}
            loading={busy}
            locale={{ emptyText: t("mcp.emptyAudit") }}
            columns={[
              {
                title: t("mcp.at"),
                dataIndex: "at",
                width: 180,
                render: (v: number) => new Date(v * 1000).toLocaleString(),
              },
              { title: t("mcp.tool"), dataIndex: "tool", width: 200 },
              { title: t("mcp.decision"), dataIndex: "decision", width: 140 },
              { title: t("mcp.actor"), dataIndex: "actor_user_id", width: 140 },
              { title: t("mcp.resource"), dataIndex: "resource" },
            ]}
          />
        </div>
      </Space>
    </AdminPage>
  );
}
