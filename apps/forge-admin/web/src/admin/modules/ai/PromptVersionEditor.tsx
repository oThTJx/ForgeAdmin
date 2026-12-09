import { App, Button, Form, Input, Modal, Space, Switch, Typography } from "antd";
import { useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import {
  missingRequiredVariables,
  renderPromptPreview,
  type PromptVariableDraft,
} from "./promptPreview";

type MessageDraft = { role: string; content: string };

type Props = {
  versionId: string;
  status: string;
  messages: MessageDraft[];
  variables: PromptVariableDraft[];
  canPublish: boolean;
  onChangeMessages?: (messages: MessageDraft[]) => void;
  onPublish?: () => Promise<void> | void;
};

export function PromptVersionEditor({
  versionId,
  status,
  messages,
  variables,
  canPublish,
  onChangeMessages,
  onPublish,
}: Props) {
  const { t } = useTranslation();
  const { message } = App.useApp();
  const readOnly = status === "published" || status === "archived";
  const [previewValues, setPreviewValues] = useState<Record<string, string>>({});
  const [confirmOpen, setConfirmOpen] = useState(false);

  const defaults = useMemo(() => {
    const map: Record<string, string> = {};
    for (const v of variables) {
      if (v.default) map[v.name] = v.default;
    }
    return map;
  }, [variables]);

  const missing = missingRequiredVariables(messages, variables, previewValues);

  const runPreview = () => {
    if (missing.length > 0) {
      message.error(t("ai.promptMissingVars", { vars: missing.join(", ") }));
      return;
    }
    message.success(t("ai.promptPreviewOk"));
  };

  return (
    <Space direction="vertical" style={{ width: "100%" }} size="middle">
      <Typography.Text>
        {t("ai.promptVersion")}: <Typography.Text code>{versionId}</Typography.Text> ·{" "}
        <span data-testid={`prompt-status-${versionId}`}>{status}</span>
      </Typography.Text>
      {messages.map((msg, idx) => (
        <div key={`${msg.role}-${idx}`}>
          <Typography.Text type="secondary">{msg.role}</Typography.Text>
          <Input.TextArea
            data-testid={`prompt-message-${idx}`}
            value={msg.content}
            disabled={readOnly}
            rows={4}
            onChange={(e) => {
              if (!onChangeMessages) return;
              const next = messages.slice();
              next[idx] = { ...msg, content: e.target.value };
              onChangeMessages(next);
            }}
          />
          {!readOnly ? null : (
            <Typography.Paragraph type="secondary" data-testid="prompt-readonly-hint">
              {t("ai.promptPublishedReadonly")}
            </Typography.Paragraph>
          )}
          <Typography.Paragraph data-testid={`prompt-preview-${idx}`}>
            {renderPromptPreview(msg.content, previewValues, defaults)}
          </Typography.Paragraph>
        </div>
      ))}
      <Form layout="inline">
        {variables.map((v) => (
          <Form.Item key={v.name} label={v.name}>
            <Input
              data-testid={`prompt-var-${v.name}`}
              value={previewValues[v.name] ?? ""}
              onChange={(e) =>
                setPreviewValues((prev) => ({ ...prev, [v.name]: e.target.value }))
              }
            />
          </Form.Item>
        ))}
        <Button onClick={runPreview}>{t("ai.promptPreview")}</Button>
      </Form>
      {missing.length > 0 ? (
        <Typography.Text type="danger" data-testid="prompt-missing-vars">
          {t("ai.promptMissingVars", { vars: missing.join(", ") })}
        </Typography.Text>
      ) : null}
      <Space>
        <Switch checked={canPublish} disabled checkedChildren="publish" />
        <Button
          type="primary"
          disabled={!canPublish || status !== "draft"}
          data-testid="prompt-publish"
          onClick={() => setConfirmOpen(true)}
        >
          {t("ai.publishPrompt")}
        </Button>
      </Space>
      <Modal
        title={t("ai.publishConfirmTitle")}
        open={confirmOpen}
        okText={t("ai.publishPrompt")}
        onCancel={() => setConfirmOpen(false)}
        onOk={async () => {
          await onPublish?.();
          setConfirmOpen(false);
        }}
      >
        <Typography.Paragraph>{t("ai.publishConfirmBody")}</Typography.Paragraph>
      </Modal>
    </Space>
  );
}
