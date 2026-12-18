import { useQueryErrorNotice } from "@/runtime/use-query-error-notice";
import { AdminState } from "@/ui/AdminState";
import { Button, Card, Input, Typography, message } from "antd";
import { useEffect, useState } from "react";
import { useSettingsEntries, useUpdateSetting, type SettingsEntry } from "../api";
import { settingsEntryTitle } from "../model";

export default function DeploymentSettingsPage() {
  const { data: entries, error } = useSettingsEntries("deployment");
  const updateSetting = useUpdateSetting();
  const [drafts, setDrafts] = useState<Record<string, string>>({});
  const [busy, setBusy] = useState<string | null>(null);

  // Drafts are edits on top of the fetched list; a refetch (save/invalidate)
  // reseeds them from the server value.
  useEffect(() => {
    if (!entries) return;
    const next: Record<string, string> = {};
    for (const entry of entries) {
      next[entry.key] = entry.value == null ? "" : String(entry.value);
    }
    setDrafts(next);
  }, [entries]);

  useQueryErrorNotice(error, message.error);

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
      await updateSetting.mutateAsync({ key: entry.key, value });
      message.success(`${settingsEntryTitle(entry)} saved`);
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
      {entries === undefined ? (
        <AdminState title="Loading…" />
      ) : (
        <div className="fa-settings-grid">
          {entries.map((entry) => (
            <Card key={entry.key} size="small">
              <Typography.Text strong>{settingsEntryTitle(entry)}</Typography.Text>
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
