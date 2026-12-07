import {
  App,
  Button,
  Card,
  Form,
  Input,
  InputNumber,
  Popconfirm,
  Space,
  Switch,
  Table,
  Tag,
  Typography,
} from "antd";
import { useCallback, useEffect, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { AdminPage } from "@/components/AdminPage";
import { FormRowsSkeleton, TableSkeleton } from "@/components/skeletons";
import { adminApi } from "@/forge-client";
import { useAsyncResource } from "@/shell/use-async-resource";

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
    last_secret_rotated_at?: string | null;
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
          <>
            <div className="fa-page-skeleton-card">
              <FormRowsSkeleton fields={4} />
            </div>
            <div className="fa-page-skeleton-card">
              <FormRowsSkeleton fields={3} />
            </div>
          </>
        ) : null}
        {providers.map((p) => (
          <ProviderFormCard
            key={p.provider_key}
            provider={p}
            title={localeTitle(p)}
            onSaved={load}
          />
        ))}
        {kind === "payment" ? <PaymentEventsPanel /> : null}
      </Space>
    </AdminPage>
  );
}

type PaymentEventRow = {
  provider: string;
  event_id: string;
  status: string;
  out_trade_no?: string | null;
  amount_cents?: number | null;
  trade_state?: string | null;
  enqueue_error?: string | null;
  created_at_unix: number;
};

function PaymentEventsPanel() {
  const { t } = useTranslation();
  const { message } = App.useApp();
  const resource = useAsyncResource(
    useCallback(() => adminApi.integrations.paymentEvents({ start: 0, limit: 50 }), []),
    { data: [] as PaymentEventRow[], total: 0 },
    { onError: (text) => message.error(text) },
  );
  const rows = resource.data.data ?? [];

  const redrive = async (row: PaymentEventRow) => {
    try {
      await adminApi.integrations.redrivePaymentEvent(row.provider, row.event_id);
      message.success(t("integrations.redriveOk"));
      await resource.reload();
    } catch (e) {
      message.error(e instanceof Error ? e.message : String(e));
    }
  };

  return (
    <Card title={t("integrations.paymentEventsTitle")} extra={
      <Button onClick={() => void resource.reload()} loading={resource.loading}>{t("common.refresh")}</Button>
    }>
      {resource.initialLoading ? (
        <TableSkeleton rows={4} columns={5} />
      ) : (
      <Table<PaymentEventRow>
        rowKey={(r) => `${r.provider}:${r.event_id}`}
        size="small"
        loading={resource.loading}
        dataSource={rows}
        pagination={false}
        columns={[
          { title: t("integrations.provider"), dataIndex: "provider", width: 120 },
          { title: "event_id", dataIndex: "event_id", ellipsis: true },
          { title: t("messaging.status"), dataIndex: "status", width: 130 },
          {
            title: "out_trade_no",
            dataIndex: "out_trade_no",
            render: (v?: string | null) => v || "—",
          },
          {
            title: t("integrations.amountCents"),
            dataIndex: "amount_cents",
            width: 110,
            render: (v?: number | null) => (v == null ? "—" : String(v)),
          },
          {
            title: t("integrations.enqueueError"),
            dataIndex: "enqueue_error",
            ellipsis: true,
            render: (v?: string | null) => v || "—",
          },
          {
            title: t("common.operations"),
            key: "ops",
            width: 100,
            render: (_: unknown, row) =>
              ["claimed", "enqueue_failed"].includes(row.status) ? (
                <Button type="link" onClick={() => void redrive(row)}>
                  {t("integrations.redrive")}
                </Button>
              ) : null,
          },
        ]}
      />
      )}
    </Card>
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
  const [testTarget, setTestTarget] = useState("");
  const conn = provider.connection;
  const configuredSecrets = new Set(conn?.secrets_configured ?? []);
  const needsTestTarget = provider.kind === "email" || provider.kind === "sms";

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
    if (needsTestTarget && !testTarget.trim()) {
      message.warning(t("integrations.testTargetRequired"));
      return;
    }
    try {
      const res = await adminApi.integrations.test(provider.provider_key, {
        target: needsTestTarget ? testTarget.trim() : undefined,
      });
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
          <Popconfirm
            title={`${t("integrations.disable")}?`}
            okText={t("integrations.disable")}
            okButtonProps={{ danger: true }}
            onConfirm={() => disable()}
          >
            <Button danger>{t("integrations.disable")}</Button>
          </Popconfirm>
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
        {needsTestTarget ? (
          <Form.Item label={t("integrations.testTarget")} required>
            <Input
              value={testTarget}
              onChange={(e) => setTestTarget(e.target.value)}
              placeholder={
                provider.kind === "email"
                  ? t("integrations.testTargetEmailHint")
                  : t("integrations.testTargetSmsHint")
              }
            />
          </Form.Item>
        ) : null}
      </Form>
      {conn?.last_secret_rotated_at ? (
        <Typography.Paragraph type="secondary" style={{ marginBottom: 8 }}>
          {t("integrations.lastSecretRotated")}: {conn.last_secret_rotated_at}
        </Typography.Paragraph>
      ) : null}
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
