import { App, Button, Form, Input, Modal, Space, Typography } from "antd";
import { useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { AiCodeValue, AiSection, AiStatusTag } from "./AiUi";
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
  onSaveDraft?: () => Promise<void> | void;
  savePending?: boolean;
};

export function PromptVersionEditor({
  versionId,
  status,
  messages,
  variables,
  canPublish,
  onChangeMessages,
  onPublish,
  onSaveDraft,
  savePending,
}: Props) {
  const { t } = useTranslation();
  const { message } = App.useApp();
  const readOnly = status === "published" || status === "archived";
  const [previewValues, setPreviewValues] = useState<Record<string, string>>({});
  const [confirmOpen, setConfirmOpen] = useState(false);

  const defaults = useMemo(() => {
    const map: Record<string, string> = {};
    for (const variable of variables) {
      if (variable.default) map[variable.name] = variable.default;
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
    <Space orientation="vertical" style={{ width: "100%" }} size="large">
      <AiSection
        title={
          <Space size={8}>
            <span>{t("ai.promptVersion")}</span>
            <AiCodeValue>{versionId}</AiCodeValue>
            <span data-testid={`prompt-status-${versionId}`}>
              <AiStatusTag status={status} />
            </span>
          </Space>
        }
        description={readOnly ? t("ai.promptPublishedReadonly") : t("ai.promptsHint")}
      >
        <Space orientation="vertical" style={{ width: "100%" }} size="middle">
          {messages.map((msg, index) => (
            <div key={`${msg.role}-${index}`} className="fa-ai-prompt-editor">
              <div className="fa-ai-prompt-role">{msg.role}</div>
              <Input.TextArea
                data-testid={`prompt-message-${index}`}
                value={msg.content}
                disabled={readOnly}
                rows={5}
                onChange={(event) => {
                  if (!onChangeMessages) return;
                  const next = messages.slice();
                  next[index] = { ...msg, content: event.target.value };
                  onChangeMessages(next);
                }}
              />
              {readOnly ? (
                <Typography.Paragraph
                  type="secondary"
                  data-testid="prompt-readonly-hint"
                  style={{ margin: "6px 0 0" }}
                >
                  {t("ai.promptPublishedReadonly")}
                </Typography.Paragraph>
              ) : null}
              <div className="fa-ai-prompt-preview" data-testid={`prompt-preview-${index}`}>
                {renderPromptPreview(msg.content, previewValues, defaults)}
              </div>
            </div>
          ))}
        </Space>
      </AiSection>

      <AiSection title={t("ai.promptPreview")} description={t("ai.sectionPreviewHint")}>
        <Form layout="vertical" requiredMark="optional">
          <div className="fa-ai-filter-grid">
            {variables.map((variable) => (
              <Form.Item key={variable.name} label={variable.name}>
                <Input
                  data-testid={`prompt-var-${variable.name}`}
                  value={previewValues[variable.name] ?? ""}
                  onChange={(event) =>
                    setPreviewValues((previous) => ({
                      ...previous,
                      [variable.name]: event.target.value,
                    }))
                  }
                />
              </Form.Item>
            ))}
            <div className="fa-ai-filter-actions">
              <Button onClick={runPreview}>{t("ai.promptPreview")}</Button>
            </div>
          </div>
        </Form>
        {missing.length > 0 ? (
          <Typography.Text type="danger" data-testid="prompt-missing-vars">
            {t("ai.promptMissingVars", { vars: missing.join(", ") })}
          </Typography.Text>
        ) : null}
      </AiSection>

      <div className="fa-ai-prompt-actions">
        {onSaveDraft ? (
          <Button loading={savePending} onClick={() => void onSaveDraft()}>
            {t("ai.saveDraft")}
          </Button>
        ) : null}
        <Button
          type="primary"
          disabled={!canPublish || status !== "draft"}
          data-testid="prompt-publish"
          onClick={() => setConfirmOpen(true)}
        >
          {t("ai.publishPrompt")}
        </Button>
      </div>

      <Modal
        title={t("ai.publishConfirmTitle")}
        open={confirmOpen}
        okText={t("ai.publishPrompt")}
        cancelText={t("ai.cancel")}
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
