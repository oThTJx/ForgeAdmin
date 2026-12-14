import { EyeOutlined, MailOutlined, MessageOutlined } from "@ant-design/icons";
import { App, Button, Drawer, Input, Space, Switch, Table, Tag, Typography } from "antd";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { useIdentity } from "@/core/auth/identity";
import { hasPermission } from "@/core/resources/resource-registry";
import { DIALOG_WIDTHS } from "@/core/platform/dialogs";
import { adminQueryKeys } from "@/core/query/keys";
import { adminApi } from "@/runtime/forge-client";
import { useAsyncResource } from "@/runtime/use-async-resource";

export type VerificationChannel = "email" | "sms";

type Policy = {
  channel: VerificationChannel;
  test_mode: boolean;
  test_recipients: string[];
};

type TestMessage = {
  id: string;
  challenge_key: string;
  channel: VerificationChannel;
  destination_masked: string;
  expires_at: number;
  created_at: number;
  revealed_at?: number | null;
  revealed_by?: string | null;
};

function emptyPolicy(channel: VerificationChannel): Policy {
  return { channel, test_mode: false, test_recipients: [] };
}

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

/**
 * Channel-level verification policy state shared by the provider workbench.
 * Pass a null channel for kinds without a verification policy; no request is made.
 */
export function useVerificationPolicy(
  channel: VerificationChannel | null,
  onChange?: () => void,
) {
  const { message, modal } = App.useApp();
  const { t } = useTranslation();
  const { data: identity } = useIdentity();
  const canReveal = hasPermission(
    identity?.permissions ?? [],
    "integrations",
    "verification_test.reveal",
  );
  const [testMode, setTestModeState] = useState(false);
  const [recipients, setRecipientsState] = useState("");
  const [inboxOpen, setInboxOpen] = useState(false);
  const initialized = useRef<VerificationChannel | null>(null);
  const activeChannel = channel ?? "email";

  const loadPolicy = useCallback(async (): Promise<Policy> => {
    if (!channel) return emptyPolicy(activeChannel);
    const response = await adminApi.integrations.verificationPolicies();
    return (
      response.data.find((policy) => policy.channel === channel) ??
      emptyPolicy(channel)
    ) as Policy;
  }, [channel, activeChannel]);
  const policy = useAsyncResource(
    adminQueryKeys.integrations.verificationPolicy(activeChannel),
    loadPolicy,
    emptyPolicy(activeChannel),
  );
  const { reload: reloadPolicy } = policy;

  useEffect(() => {
    if (!channel || policy.initialLoading || initialized.current === channel) return;
    initialized.current = channel;
    setTestModeState(policy.data.test_mode);
    setRecipientsState(policy.data.test_recipients.join("\n"));
  }, [channel, policy.data, policy.initialLoading]);

  const loadMessages = useCallback(async (): Promise<TestMessage[]> => {
    if (!channel) return [];
    const response = await adminApi.integrations.verificationTestMessages();
    return response.data.filter((row) => row.channel === channel);
  }, [channel]);
  const inbox = useAsyncResource(
    adminQueryKeys.integrations.verificationTestMessages(activeChannel),
    loadMessages,
    [] as TestMessage[],
  );
  const { reload: reloadInbox } = inbox;

  const normalizedRecipients = useMemo(
    () => splitRecipients(recipients),
    [recipients],
  );

  const setTestMode = useCallback(
    (value: boolean) => {
      setTestModeState(value);
      onChange?.();
    },
    [onChange],
  );
  const setRecipients = useCallback(
    (value: string) => {
      setRecipientsState(value);
      onChange?.();
    },
    [onChange],
  );

  const save = useCallback(async () => {
    if (!channel) return;
    await adminApi.integrations.putVerificationPolicy(channel, {
      test_mode: testMode,
      test_recipients: normalizedRecipients,
    });
    await reloadPolicy({ silent: true });
  }, [channel, testMode, normalizedRecipients, reloadPolicy]);

  const openInbox = useCallback(() => {
    setInboxOpen(true);
    void reloadInbox({ silent: true });
  }, [reloadInbox]);

  const reveal = useCallback(
    async (row: TestMessage) => {
      try {
        const response = await adminApi.integrations.revealVerificationTestMessage(
          row.id,
        );
        modal.info({
          title: t("integrations.verification.testCodeTitle"),
          content: (
            <Space orientation="vertical">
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
        await reloadInbox({ silent: true });
      } catch (error) {
        message.error(error instanceof Error ? error.message : String(error));
      }
    },
    [message, modal, reloadInbox, t],
  );

  return {
    testMode,
    setTestMode,
    recipients,
    setRecipients,
    normalizedRecipients,
    save,
    inbox: { data: inbox.data, loading: inbox.loading },
    inboxOpen,
    openInbox,
    closeInbox: () => setInboxOpen(false),
    reveal,
    canReveal,
  };
}

export type VerificationPolicyController = ReturnType<typeof useVerificationPolicy>;

export function VerificationPolicySection({
  channel,
  allowWrite,
  policy,
}: {
  channel: VerificationChannel;
  allowWrite: boolean;
  policy: VerificationPolicyController;
}) {
  const { t } = useTranslation();
  const Icon = channel === "email" ? MailOutlined : MessageOutlined;

  return (
    <section className="fa-provider-verification">
      <div className="fa-form-section-heading">
        <Icon />
        <div>
          <h3>{t("integrations.verification.title")}</h3>
          <p>{t("integrations.verification.hint")}</p>
        </div>
      </div>
      <div className="fa-verification-policy-grid">
        <label>
          <span>{t("integrations.verification.testMode")}</span>
          <Switch
            checked={policy.testMode}
            disabled={!allowWrite}
            onChange={policy.setTestMode}
            aria-label={t("integrations.verification.testMode")}
          />
        </label>
        <label className="is-wide">
          <span>{t("integrations.verification.allowlist")}</span>
          <Input.TextArea
            value={policy.recipients}
            disabled={!allowWrite}
            rows={4}
            onChange={(event) => policy.setRecipients(event.target.value)}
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
        <Tag color={policy.testMode ? "gold" : "default"}>
          {policy.testMode
            ? t("integrations.verification.allTest")
            : t("integrations.verification.production")}
        </Tag>
        <span>
          {policy.normalizedRecipients.length
            ? t("integrations.verification.allowCount", {
                count: policy.normalizedRecipients.length,
              })
            : t("integrations.verification.noAllowlist")}
        </span>
        <Button icon={<EyeOutlined />} onClick={policy.openInbox}>
          {t("integrations.verification.testInbox")}
        </Button>
      </div>

      <Drawer
        title={t("integrations.verification.testInbox")}
        open={policy.inboxOpen}
        onClose={policy.closeInbox}
        size={DIALOG_WIDTHS.formDrawerWide}
        destroyOnHidden
      >
        <Table<TestMessage>
          rowKey="id"
          size="small"
          loading={policy.inbox.loading}
          dataSource={policy.inbox.data}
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
                policy.canReveal ? (
                  <Button size="small" onClick={() => void policy.reveal(row)}>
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
