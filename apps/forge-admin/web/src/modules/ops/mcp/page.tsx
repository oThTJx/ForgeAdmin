import { ReloadOutlined } from "@ant-design/icons";
import { adminQueryKeys } from "@/core/query/keys";
import { queryPolicy } from "@/core/query/policies";
import { useQueryErrorNotice } from "@/runtime/use-query-error-notice";
import { useQuery } from "@tanstack/react-query";
import { App, Button, Card, Space, Table, Tag } from "antd";
import { useCallback } from "react";
import { useTranslation } from "react-i18next";
import { AdminPage } from "@/ui/AdminPage";
import { USER_SELECT_EDITOR } from "@/core/crud/presets";
import { useAsyncLabels } from "@/core/crud/use-async-labels";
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
  const actorLabels = useAsyncLabels(
    USER_SELECT_EDITOR,
    calls
      .map((call) => call.actor_user_id)
      .filter((value): value is string => Boolean(value)),
  );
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
        <Card className="fa-card" title={t("mcp.allowlist")}>
          <Space wrap>
            {allowlist.map((name) => (
              <Tag key={name}>{name}</Tag>
            ))}
          </Space>
        </Card>

        <Card className="fa-card fa-table-card" title={t("mcp.tools")}>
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
        </Card>

        <Card className="fa-card fa-table-card" title={t("mcp.recent")}>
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
              {
                title: t("mcp.decision"),
                dataIndex: "decision",
                width: 140,
                render: (value: string) => (
                  <Tag color={value === "allow" ? "green" : "red"}>
                    {t(`mcp.decisionValues.${value}`) === `mcp.decisionValues.${value}`
                      ? value
                      : t(`mcp.decisionValues.${value}`)}
                  </Tag>
                ),
              },
              {
                title: t("mcp.actor"),
                dataIndex: "actor_user_id",
                width: 160,
                ellipsis: true,
                render: (value?: string | null) =>
                  value ? actorLabels.get(value) ?? value : "-",
              },
              { title: t("mcp.resource"), dataIndex: "resource" },
            ]}
          />
        </Card>
      </Space>
    </AdminPage>
  );
}
