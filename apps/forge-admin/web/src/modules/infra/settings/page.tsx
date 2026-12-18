import { useIdentity } from "@/core/auth/identity";
import { client } from "@/runtime/forge-client";
import { AdminState } from "@/ui/AdminState";
import { Card, Switch, Typography, message } from "antd";
import { useCallback, useEffect, useState } from "react";

type SettingsEntry = {
  key: string;
  value_type: "bool" | "int" | "string";
  scope: "deployment" | "tenant" | "tenant_product";
  group: string;
  title_i18n: Record<string, string>;
  description?: string | null;
  default?: unknown;
  value?: unknown;
  source?: string;
  has_tenant_override?: boolean;
};

function title(entry: SettingsEntry): string {
  return entry.title_i18n["zh-CN"] ?? entry.title_i18n["en-US"] ?? entry.key;
}

function shellScope(identity: { scope?: string; domain?: string } | undefined) {
  if (identity?.scope === "control") return "deployment";
  if (identity?.scope === "product") return "tenant_product";
  if (identity?.scope === "tenant_base") return "tenant";
  return identity?.domain === "platform" ? "deployment" : "tenant";
}

export default function SettingsPage() {
  const { data: identity } = useIdentity();
  const scope = shellScope(identity);
  const [entries, setEntries] = useState<SettingsEntry[] | null>(null);
  const [busy, setBusy] = useState<string | null>(null);

  const load = useCallback(async () => {
    const res = await client.get<{ data: SettingsEntry[] }>("/admin/settings");
    setEntries(
      (res.data ?? []).filter(
        (entry) =>
          entry.scope === scope &&
          (scope === "deployment" || !entry.key.startsWith("system_channel.")),
      ),
    );
  }, [scope]);

  useEffect(() => {
    void load().catch((err: Error) => message.error(err.message));
  }, [load]);

  const update = async (entry: SettingsEntry, value: unknown) => {
    setBusy(entry.key);
    try {
      await client.put(`/admin/settings/${encodeURIComponent(entry.key)}`, {
        value,
      });
      await load();
      message.success(`${title(entry)} 已保存`);
    } catch (err) {
      message.error((err as Error).message);
    } finally {
      setBusy(null);
    }
  };

  return (
    <div className="fa-settings-page">
      <Typography.Title level={4}>系统设置</Typography.Title>
      <Typography.Paragraph type="secondary">
        运营期产品开关。部署参数、密钥与 Cargo feature 不在此处。
      </Typography.Paragraph>
      {entries === null ? (
        <AdminState title="加载中…" />
      ) : entries.length === 0 ? (
        <AdminState title="当前作用域暂无可用设置项" />
      ) : (
        <div className="fa-settings-grid">
          {entries.map((entry) => (
            <Card key={entry.key} size="small">
              <Typography.Text strong>{title(entry)}</Typography.Text>
              <div>
                <Typography.Text type="secondary">{entry.key}</Typography.Text>
              </div>
              {entry.description ? (
                <Typography.Paragraph type="secondary">
                  {entry.description}
                </Typography.Paragraph>
              ) : null}
              {entry.value_type === "bool" ? (
                <Switch
                  checked={Boolean(entry.value)}
                  loading={busy === entry.key}
                  onChange={(checked) => void update(entry, checked)}
                />
              ) : (
                <Typography.Text>{String(entry.value)}</Typography.Text>
              )}
            </Card>
          ))}
        </div>
      )}
    </div>
  );
}
