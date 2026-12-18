import { useCallback, useEffect, useState } from "react";
import {
  App,
  Button,
  Card,
  Input,
  Popconfirm,
  Select,
  Space,
  Switch,
  Table,
  Tag,
  Typography,
} from "antd";
import type { ColumnsType } from "antd/es/table";
import { useIdentity } from "@/core/auth/identity";
import { client } from "@/runtime/forge-client";
import { AdminPage } from "@/ui/AdminPage";
import { AdminState } from "@/ui/AdminState";

export type BusinessMessagingScope = "deployment" | "tenant" | "tenant_product";

type ConfigRow = {
  id: string;
  data_scope: BusinessMessagingScope;
  tenant_id: string | null;
  tenant_product_id?: string | null;
  kind: string;
  provider_key: string;
  enabled: boolean;
};

type ScopeConfig = {
  read: string;
  manage: string;
};

const SCOPE_PERMISSIONS: Record<BusinessMessagingScope, ScopeConfig> = {
  deployment: {
    read: "messaging.business.deployment.access",
    manage: "messaging.business.deployment.manage",
  },
  tenant: {
    read: "messaging.business.access",
    manage: "messaging.business.manage",
  },
  tenant_product: {
    read: "messaging.business.access",
    manage: "messaging.business.manage",
  },
};

function allows(permissions: readonly string[], code: string): boolean {
  return permissions.some((pattern) => {
    if (pattern === "*" || pattern === code) return true;
    if (!pattern.endsWith(".*")) return false;
    const head = pattern.slice(0, -2);
    return head.length > 0 && code.startsWith(`${head}.`);
  });
}

export function BusinessMessagingPage({
  scope,
}: {
  scope: BusinessMessagingScope;
}) {
  const { message } = App.useApp();
  const permissions = useIdentity().data?.permissions ?? [];
  const gate = SCOPE_PERMISSIONS[scope];
  const canManage = allows(permissions, gate.manage);
  const [rows, setRows] = useState<ConfigRow[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [kind, setKind] = useState("sms");
  const [providerKey, setProviderKey] = useState("");
  const [enabled, setEnabled] = useState(true);
  const [saving, setSaving] = useState(false);

  const load = useCallback(async () => {
    setLoading(true);
    setError(null);
    try {
      const result = await client.get<{ data: ConfigRow[] }>(
        `/admin/messaging-business/config?data_scope=${scope}`,
      );
      setRows(result.data ?? []);
    } catch (err) {
      setError((err as Error).message);
    } finally {
      setLoading(false);
    }
  }, [scope]);

  useEffect(() => {
    void load();
  }, [load]);

  const save = async () => {
    if (!providerKey.trim()) {
      message.error("provider key is required");
      return;
    }
    setSaving(true);
    try {
      await client.put("/admin/messaging-business/config", {
        data_scope: scope,
        kind: kind.trim(),
        provider_key: providerKey.trim(),
        enabled,
        config_json: {},
      });
      setProviderKey("");
      await load();
      message.success("saved");
    } catch (err) {
      message.error((err as Error).message);
    } finally {
      setSaving(false);
    }
  };

  const remove = async (row: ConfigRow) => {
    try {
      await client.del(
        `/admin/messaging-business/config/${encodeURIComponent(row.kind)}/${encodeURIComponent(
          row.provider_key,
        )}?data_scope=${scope}`,
      );
      await load();
      message.success("removed");
    } catch (err) {
      message.error((err as Error).message);
    }
  };

  const columns: ColumnsType<ConfigRow> = [
    { title: "Kind", dataIndex: "kind", width: 100 },
    { title: "Provider", dataIndex: "provider_key" },
    {
      title: "Scope",
      dataIndex: "data_scope",
      width: 120,
      render: (value: BusinessMessagingScope, row) => (
        <Tag color={value === "deployment" ? "blue" : "green"}>
          {value === "deployment"
            ? "Platform"
            : value === "tenant_product"
              ? row.tenant_product_id || row.tenant_id || "Product"
              : row.tenant_id || "Tenant"}
        </Tag>
      ),
    },
    {
      title: "Enabled",
      dataIndex: "enabled",
      width: 100,
      render: (value: boolean) => (value ? "On" : "Off"),
    },
  ];
  if (canManage) {
    columns.push({
      title: "Actions",
      key: "actions",
      width: 110,
      render: (_: unknown, row) => (
        <Popconfirm title="Remove this config?" onConfirm={() => void remove(row)}>
          <Button danger size="small">
            Remove
          </Button>
        </Popconfirm>
      ),
    });
  }

  return (
    <AdminPage
      title={
        scope === "deployment"
          ? "Business messaging (platform)"
          : "Business messaging (tenant)"
      }
      subtitle={
        scope === "deployment"
          ? "Deployment-scoped outbound configuration for platform self-use."
          : "Tenant-scoped outbound configuration for product features."
      }
      extra={
        <Button onClick={() => void load()} loading={loading}>
          Refresh
        </Button>
      }
    >
      <Space direction="vertical" style={{ width: "100%" }} size="middle">
        <Card size="small">
          <Typography.Paragraph type="secondary" style={{ marginBottom: 12 }}>
            Scope is explicit: {scope}. Rows in the other scope are never read or
            updated from this page.
          </Typography.Paragraph>
          {canManage ? (
            <Space wrap>
              <Select
                value={kind}
                style={{ width: 120 }}
                options={[
                  { value: "sms", label: "SMS" },
                  { value: "email", label: "Email" },
                ]}
                onChange={setKind}
              />
              <Input
                placeholder="Provider key"
                value={providerKey}
                onChange={(event) => setProviderKey(event.target.value)}
                style={{ width: 200 }}
              />
              <Switch checked={enabled} onChange={setEnabled} />
              <Button type="primary" loading={saving} onClick={() => void save()}>
                Save
              </Button>
            </Space>
          ) : null}
        </Card>
        <div className="fa-card fa-table-card">
          <Table<ConfigRow>
            rowKey="id"
            loading={loading}
            dataSource={rows}
            columns={columns}
            pagination={false}
            locale={{
              emptyText: error ? (
                <AdminState
                  tone="error"
                  title="Load failed"
                  description={error}
                  action={<Button onClick={() => void load()}>Retry</Button>}
                />
              ) : (
                <AdminState
                  title={
                    loading ? "Loading…" : "No business messaging connections"
                  }
                />
              ),
            }}
          />
        </div>
      </Space>
    </AdminPage>
  );
}
