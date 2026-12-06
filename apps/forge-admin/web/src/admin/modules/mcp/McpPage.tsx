import { ReloadOutlined } from "@ant-design/icons";
import { App, Button, Space, Table, Tag, Typography } from "antd";
import { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { AdminPage } from "../../../components/AdminPage";
import { adminApi } from "../../../forge-client";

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

export function McpPage() {
  const { t } = useTranslation();
  const { message } = App.useApp();
  const [tools, setTools] = useState<McpTool[]>([]);
  const [allowlist, setAllowlist] = useState<string[]>([]);
  const [calls, setCalls] = useState<McpCall[]>([]);
  const [busy, setBusy] = useState(false);

  const load = useCallback(async () => {
    setBusy(true);
    try {
      const [toolBody, auditBody] = await Promise.all([
        adminApi.mcp.tools(),
        adminApi.mcp.audit({ limit: 50 }),
      ]);
      setAllowlist(toolBody.allowlist || []);
      setTools(toolBody.tools || []);
      setCalls(auditBody.data || []);
    } catch (error) {
      message.error((error as Error).message || t("mcp.loadFailed"));
    } finally {
      setBusy(false);
    }
  }, [message, t]);

  useEffect(() => {
    void load();
  }, [load]);

  return (
    <AdminPage
      title={t("mcp.title")}
      subtitle={t("mcp.subtitle")}
      extra={
        <Button icon={<ReloadOutlined />} onClick={() => void load()} loading={busy}>
          {t("mcp.refresh")}
        </Button>
      }
    >
      <Space direction="vertical" size="large" style={{ width: "100%" }}>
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
