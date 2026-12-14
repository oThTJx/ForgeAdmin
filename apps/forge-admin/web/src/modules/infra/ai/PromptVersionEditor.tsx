import { DeleteOutlined, PlusOutlined } from "@ant-design/icons";
import { App, Button, Form, Input, Modal, Select, Space, Switch, Typography } from "antd";
import { useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { AiCodeValue, AiSection, AiStatusTag } from "./AiUi";
import {
  missingRequiredVariables,
  PROMPT_ROLES,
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
  onChangeVariables?: (variables: PromptVariableDraft[]) => void;
  onPublish?: () => Promise<void> | void;
  onSaveDraft?: () => Promise<void> | void;
  savePending?: boolean;
  /** Shared configuration is read-only for tenant admins. */
  locked?: boolean;
};

export function PromptVersionEditor({
  versionId,
  status,
  messages,
  variables,
  canPublish,
  onChangeMessages,
  onChangeVariables,
  onPublish,
  onSaveDraft,
  savePending,
  locked = false,
}: Props) {
  const { t } = useTranslation();
  const { message } = App.useApp();
  const readOnly = status === "published" || status === "archived";
  const writeLocked = readOnly || locked;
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

  const updateMessage = (index: number, patch: Partial<MessageDraft>) => {
    if (!onChangeMessages || writeLocked) return;
    const next = messages.slice();
    next[index] = { ...messages[index], ...patch };
    onChangeMessages(next);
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
        description={readOnly ? t("ai.promptPublishedReadonly") : t("ai.promptEditorHint")}
        extra={
          !writeLocked ? (
            <Button
              icon={<PlusOutlined />}
              data-testid="prompt-add-message"
              onClick={() =>
                onChangeMessages?.([
                  ...messages,
                  { role: "user", content: "" },
                ])
              }
            >
              {t("ai.addPromptMessage")}
            </Button>
          ) : null
        }
      >
        <Space orientation="vertical" style={{ width: "100%" }} size="middle">
          {messages.length === 0 ? (
            <Typography.Text type="secondary">{t("ai.emptyPromptMessages")}</Typography.Text>
          ) : null}
          {messages.map((msg, index) => (
            <div key={`${msg.role}-${index}`} className="fa-ai-prompt-editor">
              <div className="fa-ai-prompt-role-row">
                <Select
                  data-testid={`prompt-role-${index}`}
                  value={msg.role}
                  disabled={writeLocked}
                  style={{ minWidth: 140 }}
                  options={PROMPT_ROLES.map((role) => ({
                    value: role,
                    label: t(`ai.promptRole.${role}`),
                  }))}
                  onChange={(role: string) => updateMessage(index, { role })}
                />
                {!writeLocked && messages.length > 1 ? (
                  <Button
                    danger
                    type="text"
                    aria-label={t("ai.deletePromptMessage")}
                    icon={<DeleteOutlined />}
                    data-testid={`prompt-remove-message-${index}`}
                    onClick={() =>
                      onChangeMessages?.(messages.filter((_, i) => i !== index))
                    }
                  />
                ) : null}
              </div>
              <Input.TextArea
                data-testid={`prompt-message-${index}`}
                value={msg.content}
                disabled={writeLocked}
                rows={5}
                placeholder={t("ai.promptMessagePlaceholder")}
                onChange={(event) => updateMessage(index, { content: event.target.value })}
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

      <AiSection title={t("ai.promptVariables")} description={t("ai.promptVariablesHint")}>
        {variables.length === 0 ? (
          <Typography.Text type="secondary">{t("ai.emptyPromptVariables")}</Typography.Text>
        ) : (
          <Space orientation="vertical" style={{ width: "100%" }} size="small">
            {variables.map((variable) => (
              <div key={variable.name} className="fa-ai-prompt-var-row">
                <AiCodeValue>{`{{${variable.name}}}`}</AiCodeValue>
                <span className="fa-ai-prompt-var-required">
                  <Switch
                    size="small"
                    data-testid={`prompt-var-required-${variable.name}`}
                    checked={variable.required}
                    disabled={writeLocked || !onChangeVariables}
                    checkedChildren={t("ai.required")}
                    unCheckedChildren={t("ai.optional")}
                    onChange={(required) =>
                      onChangeVariables?.(
                        variables.map((row) =>
                          row.name === variable.name ? { ...row, required } : row,
                        ),
                      )
                    }
                  />
                </span>
                <Input
                  data-testid={`prompt-var-default-${variable.name}`}
                  placeholder={t("ai.promptVarDefault")}
                  value={variable.default ?? ""}
                  disabled={writeLocked || !onChangeVariables}
                  onChange={(event) =>
                    onChangeVariables?.(
                      variables.map((row) =>
                        row.name === variable.name
                          ? { ...row, default: event.target.value || null }
                          : row,
                      ),
                    )
                  }
                />
              </div>
            ))}
          </Space>
        )}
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
          <Button
            loading={savePending}
            disabled={locked}
            onClick={() => void onSaveDraft()}
          >
            {t("ai.saveDraft")}
          </Button>
        ) : null}
        <Button
          type="primary"
          disabled={!canPublish || status !== "draft" || locked}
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
        cancelText={t("common.cancel")}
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
