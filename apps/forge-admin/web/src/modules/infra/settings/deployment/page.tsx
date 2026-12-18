import { client } from "@/runtime/forge-client";
import { AdminState } from "@/ui/AdminState";
import { Button, Card, Input, Typography, message } from "antd";
import { useCallback, useEffect, useState } from "react";

type SettingsEntry = {
  key: string;
  value_type: "bool" | "int" | "string";
  scope: "deployment" | "tenant";
  group: string;
  title_i18n: Record<string, string>;
  description?: string | null;
  value?: unknown;
};

function title(entry: SettingsEntry): string {
  return entry.title_i18n["zh-CN"] ?? entry.title_i18n["en-US"] ?? entry.key;
}

export default function DeploymentSettingsPage() {
  const [entries, setEntries] = useState<SettingsEntry[] | null>(null);
  const [drafts, setDrafts] = useState<Record<string, string>>({});
  const [busy, setBusy] = useState<string | null>(null);

  const load = useCallback(async () => {
    const res = await client.get<{ data: SettingsEntry[] }>("/admin/settings");
    const deployment = (res.data ?? []).filter((entry) => entry.scope === "deployment");
    setEntries(deployment);
    const next: Record<string, string> = {};
    for (const entry of deployment) {
      next[entry.key] = entry.value == null ? "" : String(entry.value);
    }
    setDrafts(next);
  }, []);

  useEffect(() => {
    void load().catch((err: Error) => message.error(err.message));
  }, [load]);

  const save = async (entry: SettingsEntry) => {
    setBusy(entry.key);
    try {
      const raw = drafts[entry.key] ?? "";
      const value =
        entry.value_type === "int"
          ? Number.parseInt(raw, 10)
          : entry.value_type === "bool"
            ? raw === "true"
            : raw;
      await client.put(`/admin/settings/${encodeURIComponent(entry.key)}`, { value });
      await load();
      message.success(`${title(entry)} saved`);
    } catch (err) {
      message.error((err as Error).message);
    } finally {
      setBusy(null);
    }
  };

  return (
    <div className="fa-settings-page">
      <Typography.Title level={4}>Deployment settings</Typography.Title>
      <Typography.Paragraph type="secondary">
        Control-plane configuration only. System transactional channel (SMTP / SMS)
        values are encrypted at rest and masked after save.
      </Typography.Paragraph>
      {entries === null ? (
        <AdminState title="Loading…" />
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
              <Input
                value={drafts[entry.key] ?? ""}
                onChange={(event) =>
                  setDrafts((prev) => ({ ...prev, [entry.key]: event.target.value }))
                }
                data-testid={`setting-${entry.key}`}
              />
              <Button
                size="small"
                style={{ marginTop: 8 }}
                loading={busy === entry.key}
                onClick={() => void save(entry)}
              >
                Save
              </Button>
            </Card>
          ))}
        </div>
      )}
    </div>
  );
}
