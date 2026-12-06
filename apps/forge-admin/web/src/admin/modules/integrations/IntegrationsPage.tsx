import {
  App,
  Button,
  Card,
  Form,
  Input,
  InputNumber,
  Space,
  Switch,
  Tag,
  Typography,
} from "antd";
import { useCallback, useEffect, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { AdminPage } from "@/components/AdminPage";
import { adminApi } from "@/forge-client";

type ProviderCard = {
  provider_key: string;
  kind: string;
  title: { "zh-CN"?: string; "en-US"?: string };
  secret_fields: string[];
  config_fields: string[];
  connection?: {
    enabled: boolean;
    config: Record<string, unknown>;
    status: string;
    source: string;
    secrets_configured: string[];
    last_probe_error?: string | null;
  } | null;
};

type KindFilter = string | "*";

function humanizeField(field: string): string {
  return field
    .replaceAll("_", " ")
    .replace(/\b\w/g, (letter) => letter.toUpperCase());
}

export function IntegrationsKindPage({ kind }: { kind: KindFilter }) {
  const { t, i18n } = useTranslation();
  const { message } = App.useApp();
  const [loading, setLoading] = useState(false);
  const [providers, setProviders] = useState<ProviderCard[]>([]);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      const res = await adminApi.integrations.list();
      const all = (res.providers ?? []) as ProviderCard[];
      setProviders(kind === "*" ? all : all.filter((p) => p.kind === kind));
    } catch (e) {
      message.error(e instanceof Error ? e.message : String(e));
    } finally {
      setLoading(false);
    }
  }, [kind, message]);

  useEffect(() => {
    void load();
  }, [load]);

  const localeTitle = useMemo(
    () => (p: ProviderCard) =>
      i18n.language?.startsWith("zh")
        ? p.title["zh-CN"] ?? p.provider_key
        : p.title["en-US"] ?? p.provider_key,
    [i18n.language],
  );

  return (
    <AdminPage title={t("integrations.title")} subtitle={t("integrations.hint")}>
      <Space direction="vertical" size="large" style={{ width: "100%" }}>
        {loading && !providers.length ? (
          <Typography.Text type="secondary">{t("common.loading")}</Typography.Text>
        ) : null}
        {providers.map((p) => (
          <ProviderFormCard
            key={p.provider_key}
            provider={p}
            title={localeTitle(p)}
            onSaved={load}
          />
        ))}
      </Space>
    </AdminPage>
  );
}

function ProviderFormCard({
  provider,
  title,
  onSaved,
}: {
  provider: ProviderCard;
  title: string;
  onSaved: () => Promise<void> | void;
}) {
  const { t } = useTranslation();
  const { message } = App.useApp();
  const [form] = Form.useForm();
  const conn = provider.connection;
  const configuredSecrets = new Set(conn?.secrets_configured ?? []);

  useEffect(() => {
    form.setFieldsValue({
      enabled: conn?.enabled ?? false,
      ...(conn?.config ?? {}),
    });
  }, [conn, form, provider.provider_key]);

  const save = async () => {
    const values = await form.validateFields();
    const { enabled, ...rest } = values as Record<string, unknown> & {
      enabled?: boolean;
    };
    const config: Record<string, unknown> = {};
    const secrets: Record<string, string | null> = {};
    for (const key of provider.config_fields) {
      if (rest[key] !== undefined && rest[key] !== null && rest[key] !== "") {
        config[key] = rest[key];
      }
    }
    for (const key of provider.secret_fields) {
      const v = rest[key];
      if (typeof v === "string") {
        secrets[key] = v;
      }
    }
    try {
      await adminApi.integrations.put(provider.provider_key, {
        enabled: Boolean(enabled),
        config,
        secrets,
      });
      message.success(t("integrations.saved"));
      await onSaved();
      form.setFields(
        provider.secret_fields.map((k) => ({ name: k, value: undefined })),
      );
    } catch (e) {
      message.error(e instanceof Error ? e.message : String(e));
    }
  };

  const test = async () => {
    try {
      const res = await adminApi.integrations.test(provider.provider_key, {});
      if (res.ok) message.success(t("integrations.testOk"));
      else message.warning(res.error || t("integrations.testFail"));
      await onSaved();
    } catch (e) {
      message.error(e instanceof Error ? e.message : String(e));
    }
  };

  const disable = async () => {
    try {
      await adminApi.integrations.disable(provider.provider_key);
      message.success(t("integrations.disabled"));
      await onSaved();
    } catch (e) {
      message.error(e instanceof Error ? e.message : String(e));
    }
  };

  return (
    <Card
      title={
        <Space>
          <span>{title}</span>
          <Tag>{provider.provider_key}</Tag>
          {conn ? (
            <Tag color={conn.enabled ? "green" : "default"}>
              {conn.enabled ? t("integrations.enabled") : t("integrations.off")}
            </Tag>
          ) : (
            <Tag>{t("integrations.unset")}</Tag>
          )}
          {conn?.source ? <Tag>{conn.source}</Tag> : null}
          {conn?.status ? <Tag>{conn.status}</Tag> : null}
        </Space>
      }
      extra={
        <Space>
          <Button onClick={() => void test()}>{t("integrations.test")}</Button>
          <Button danger onClick={() => void disable()}>
            {t("integrations.disable")}
          </Button>
          <Button type="primary" onClick={() => void save()}>
            {t("integrations.save")}
          </Button>
        </Space>
      }
    >
      <Form form={form} layout="vertical">
        <Form.Item name="enabled" label={t("integrations.enabled")} valuePropName="checked">
          <Switch />
        </Form.Item>
        {provider.config_fields.map((field) => (
          <Form.Item
            key={field}
            name={field}
            label={t(`integrations.fields.${field}`, { defaultValue: humanizeField(field) })}
          >
            {field === "port" ? <InputNumber style={{ width: "100%" }} /> : <Input />}
          </Form.Item>
        ))}
        {provider.secret_fields.map((field) => (
          <Form.Item
            key={field}
            name={field}
            label={`${t(`integrations.fields.${field}`, { defaultValue: humanizeField(field) })}${
              configuredSecrets.has(field) ? ` (${t("integrations.configured")})` : ""
            }`}
            extra={t("integrations.secretHint")}
          >
            <Input.Password placeholder={configuredSecrets.has(field) ? "••••••••" : undefined} />
          </Form.Item>
        ))}
      </Form>
      {conn?.last_probe_error ? (
        <Typography.Text type="danger">{conn.last_probe_error}</Typography.Text>
      ) : null}
    </Card>
  );
}

export function MailConfigPage() {
  return <IntegrationsKindPage kind="email" />;
}
export function SmsConfigPage() {
  return <IntegrationsKindPage kind="sms" />;
}
export function StorageConfigPage() {
  return <IntegrationsKindPage kind="storage" />;
}
export function ChannelsConfigPage() {
  return <IntegrationsKindPage kind="channel" />;
}
export function PaymentConfigPage() {
  return <IntegrationsKindPage kind="payment" />;
}
/** Legacy route: redirect to the providers console. */
export function AiConfigPage() {
  if (typeof window !== "undefined") {
    window.location.replace("/system/infra/ai/providers");
  }
  return null;
}
