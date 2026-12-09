import { EyeOutlined, SafetyCertificateOutlined } from "@ant-design/icons";
import { App, Button, Drawer, Input, Space, Switch, Table, Tag, Typography } from "antd";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { hasPermission, useIdentity } from "@/admin";
import { adminQueryKeys } from "@/admin/query/keys";
import { adminApi } from "@/forge-client";
import { useAsyncResource } from "@/shell/use-async-resource";

type Channel = "email" | "sms";

type Policy = {
  channel: Channel;
  test_mode: boolean;
  test_recipients: string[];
};

type TestMessage = {
  id: string;
  challenge_key: string;
  channel: Channel;
  destination_masked: string;
  expires_at: number;
  created_at: number;
  revealed_at?: number | null;
  revealed_by?: string | null;
};

function splitRecipients(value: string): string[] {
  return Array.from(
    new Set(
      value
        .split(/[\n,]+/)
        .map((recipient) => recipient.trim())
        .filter(Boolean),
    ),
  );
}

export function VerificationPolicyPanel({
  channel,
  allowWrite,
}: {
  channel: Channel;
  allowWrite: boolean;
}) {
  const { t } = useTranslation();
  const { message, modal } = App.useApp();
  const { data: identity } = useIdentity<{ permissions?: string[] }>();
  const canReveal = hasPermission(
    identity?.permissions ?? [],
    "integrations",
    "verification_test.reveal",
  );
  const [testMode, setTestMode] = useState(false);
  const [recipients, setRecipients] = useState("");
  const [saving, setSaving] = useState(false);
  const [inboxOpen, setInboxOpen] = useState(false);
  const initialized = useRef(false);

  const loadPolicy = useCallback(async () => {
    const response = await adminApi.integrations.verificationPolicies();
    return (
      response.data.find((policy) => policy.channel === channel) ?? {
        channel,
        test_mode: false,
        test_recipients: [],
      }
    ) as Policy;
  }, [channel]);
  const policy = useAsyncResource(
    adminQueryKeys.integrations.verificationPolicy(channel),
    loadPolicy,
    { channel, test_mode: false, test_recipients: [] } as Policy,
  );

  useEffect(() => {
    if (policy.initialLoading || initialized.current) return;
    initialized.current = true;
    setTestMode(policy.data.test_mode);
    setRecipients(policy.data.test_recipients.join("\n"));
  }, [policy.data, policy.initialLoading]);

  const loadMessages = useCallback(async () => {
    const response = await adminApi.integrations.verificationTestMessages();
    return response.data.filter((row) => row.channel === channel);
  }, [channel]);
  const inbox = useAsyncResource(
    adminQueryKeys.integrations.verificationTestMessages(channel),
    loadMessages,
    [] as TestMessage[],
  );

  const normalizedRecipients = useMemo(
    () => splitRecipients(recipients),
    [recipients],
  );
  const save = async () => {
    setSaving(true);
    try {
      await adminApi.integrations.putVerificationPolicy(channel, {
        test_mode: testMode,
        test_recipients: normalizedRecipients,
      });
      message.success(t("integrations.verification.saved"));
      await policy.reload({ silent: true });
    } catch (error) {
      message.error(error instanceof Error ? error.message : String(error));
    } finally {
      setSaving(false);
    }
  };

  const reveal = async (row: TestMessage) => {
    try {
      const response = await adminApi.integrations.revealVerificationTestMessage(row.id);
      modal.info({
        title: t("integrations.verification.testCodeTitle"),
        content: (
          <Space direction="vertical">
            <Typography.Text>{row.destination_masked}</Typography.Text>
            <Typography.Title level={3} copyable style={{ margin: 0 }}>
              {response.code}
            </Typography.Title>
            <Typography.Text type="secondary">
              {t("integrations.verification.testCodeHint")}
            </Typography.Text>
          </Space>
        ),
        okText: t("common.close"),
      });
      await inbox.reload({ silent: true });
    } catch (error) {
      message.error(error instanceof Error ? error.message : String(error));
    }
  };

  return (
    <section className="fa-verification-policy" aria-label={t("integrations.verification.title")}>
      <div className="fa-form-section-heading">
        <SafetyCertificateOutlined />
        <div>
          <h3>{t("integrations.verification.title")}</h3>
          <p>{t("integrations.verification.hint")}</p>
        </div>
      </div>
      <div className="fa-verification-policy-grid">
        <label>
          <span>{t("integrations.verification.testMode")}</span>
          <Switch
            checked={testMode}
            disabled={!allowWrite}
            onChange={setTestMode}
            aria-label={t("integrations.verification.testMode")}
          />
        </label>
        <label className="is-wide">
          <span>{t("integrations.verification.allowlist")}</span>
          <Input.TextArea
            value={recipients}
            disabled={!allowWrite}
            rows={4}
            onChange={(event) => setRecipients(event.target.value)}
            placeholder={t(
              channel === "email"
                ? "integrations.verification.emailPlaceholder"
                : "integrations.verification.smsPlaceholder",
            )}
          />
          <small>{t("integrations.verification.allowlistHint")}</small>
        </label>
      </div>
      <div className="fa-verification-policy-summary">
        <Tag color={testMode ? "gold" : "default"}>
          {testMode
            ? t("integrations.verification.allTest")
            : t("integrations.verification.production")}
        </Tag>
        <span>
          {normalizedRecipients.length
            ? t("integrations.verification.allowCount", {
                count: normalizedRecipients.length,
              })
            : t("integrations.verification.noAllowlist")}
        </span>
      </div>
      <div className="fa-provider-actions">
        <Button
          icon={<EyeOutlined />}
          onClick={() => {
            setInboxOpen(true);
            void inbox.reload({ silent: true });
          }}
        >
          {t("integrations.verification.testInbox")}
        </Button>
        {allowWrite ? (
          <Button type="primary" loading={saving} onClick={() => void save()}>
            {t("integrations.verification.save")}
          </Button>
        ) : null}
      </div>

      <Drawer
        title={t("integrations.verification.testInbox")}
        open={inboxOpen}
        onClose={() => setInboxOpen(false)}
        width={720}
        destroyOnHidden
      >
        <Table<TestMessage>
          rowKey="id"
          size="small"
          loading={inbox.loading}
          dataSource={inbox.data}
          pagination={false}
          columns={[
            {
              title: t("integrations.verification.recipient"),
              dataIndex: "destination_masked",
            },
            {
              title: t("integrations.verification.created"),
              dataIndex: "created_at",
              render: (value: number) => new Date(value * 1000).toLocaleString(),
            },
            {
              title: "",
              render: (_, row) =>
                canReveal ? (
                  <Button size="small" onClick={() => void reveal(row)}>
                    {t("integrations.verification.reveal")}
                  </Button>
                ) : null,
            },
          ]}
        />
      </Drawer>
    </section>
  );
}
