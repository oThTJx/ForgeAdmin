import { KeyOutlined } from "@ant-design/icons";
import { useIdentity } from "@/core/auth/identity";
import { client } from "@/runtime/forge-client";
import { App, Button, Checkbox, Modal, Spin, Typography } from "antd";
import { useState } from "react";
import { useTranslation } from "react-i18next";

type GrantRow = { app_key: string; scope?: string; tenant_id?: string | null };
type AppSummary = { app_key: string; title: string };
type GrantsResponse = {
  tenant_id: string | null;
  grants: GrantRow[];
  granted: string[];
  available: AppSummary[];
};

/**
 * Deployment app grants of a platform-domain user. Binding an app grants the
 * products containing it; it never grants menus (roles still do that).
 * Tenant-domain users keep their grants inside the tenant console (later pass).
 */
export function UserAppGrants({
  userId,
  onSaved,
}: {
  userId: string;
  onSaved?: () => void;
}) {
  const { message } = App.useApp();
  const { t } = useTranslation();
  const { data: identity } = useIdentity();
  const platform = identity?.domain === "platform";
  const [open, setOpen] = useState(false);
  const [loading, setLoading] = useState(false);
  const [saving, setSaving] = useState(false);
  const [data, setData] = useState<GrantsResponse | null>(null);
  const [checked, setChecked] = useState<string[]>([]);

  if (!platform) return null;

  const openModal = async () => {
    setOpen(true);
    setLoading(true);
    try {
      const res = await client.get<GrantsResponse>(
        `/admin/users/${encodeURIComponent(userId)}/apps`,
      );
      setData(res);
      setChecked(
        (res.grants ?? [])
          .filter((grant) => (grant.scope ?? "tenant") === "deployment")
          .map((grant) => grant.app_key),
      );
    } catch (err) {
      message.error((err as Error).message);
    } finally {
      setLoading(false);
    }
  };

  const tenantTarget = (data?.tenant_id ?? null) !== null;

  const save = async () => {
    if (!data || tenantTarget) return;
    setSaving(true);
    try {
      const before = new Set(
        (data.grants ?? [])
          .filter((grant) => grant.scope === "deployment")
          .map((grant) => grant.app_key),
      );
      const next = new Set(checked);
      for (const appKey of next) {
        if (!before.has(appKey)) {
          await client.post(`/admin/users/${encodeURIComponent(userId)}/apps`, {
            app_key: appKey,
            scope: "deployment",
          });
        }
      }
      for (const appKey of before) {
        if (!next.has(appKey)) {
          await client.del(
            `/admin/users/${encodeURIComponent(userId)}/apps/${encodeURIComponent(appKey)}?scope=deployment`,
          );
        }
      }
      message.success(t("common.saved"));
      setOpen(false);
      onSaved?.();
    } catch (err) {
      message.error((err as Error).message);
    } finally {
      setSaving(false);
    }
  };

  return (
    <>
      <Button
        type="link"
        size="small"
        icon={<KeyOutlined aria-hidden="true" />}
        onClick={() => void openModal()}
      >
        {t("users.appGrants", { defaultValue: "应用授权" })}
      </Button>
      <Modal
        open={open}
        title={t("users.appGrantsTitle", { defaultValue: "部署应用授权" })}
        onCancel={() => setOpen(false)}
        onOk={() => void save()}
        confirmLoading={saving}
        okButtonProps={{ disabled: tenantTarget }}
        width={560}
        destroyOnClose
      >
        {loading ? (
          <Spin />
        ) : tenantTarget ? (
          <Typography.Text type="secondary">
            {t("users.appGrantsTenantHint", {
              defaultValue: "该用户属于租户域，应用授权按租户维护（后续接入）。",
            })}
          </Typography.Text>
        ) : (
          <>
            <Typography.Paragraph type="secondary">
              {t("users.appGrantsHint", {
                defaultValue: "授权应用决定该平台用户可进入的产品；菜单仍由角色授予。",
              })}
            </Typography.Paragraph>
            <Checkbox.Group
              value={checked}
              onChange={(values) => setChecked(values as string[])}
              options={(data?.available ?? []).map((app) => ({
                value: app.app_key,
                label: app.title,
              }))}
            />
          </>
        )}
      </Modal>
    </>
  );
}
