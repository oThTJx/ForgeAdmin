import { useIdentity } from "@/core/auth/identity";
import { useQueryErrorNotice } from "@/runtime/use-query-error-notice";
import { AdminState } from "@/ui/AdminState";
import { Card, Switch, Typography, message } from "antd";
import { useState } from "react";
import {
  useSettingsEntries,
  useUpdateSetting,
  type SettingsEntry,
  type SettingsScope,
} from "./api";
import { settingsEntryTitle } from "./model";

function shellScope(identity: { scope?: string; domain?: string } | undefined): SettingsScope {
  if (identity?.scope === "control") return "deployment";
  if (identity?.scope === "product") return "tenant_product";
  if (identity?.scope === "tenant_base") return "tenant";
  return identity?.domain === "platform" ? "deployment" : "tenant";
}

export default function SettingsPage() {
  const { data: identity } = useIdentity();
  const scope = shellScope(identity);
  const { data: entries, error } = useSettingsEntries(scope);
  const updateSetting = useUpdateSetting();
  const [busy, setBusy] = useState<string | null>(null);

  useQueryErrorNotice(error, message.error);

  const update = async (entry: SettingsEntry, value: unknown) => {
    setBusy(entry.key);
    try {
      await updateSetting.mutateAsync({ key: entry.key, value });
      message.success(`${settingsEntryTitle(entry)} 已保存`);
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
      {entries === undefined ? (
        <AdminState title="加载中…" />
      ) : entries.length === 0 ? (
        <AdminState title="当前作用域暂无可用设置项" />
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
