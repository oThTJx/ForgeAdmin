import { Col, Form, Input, InputNumber, Row, Select, Typography } from "antd";
import { useTranslation } from "react-i18next";
import { AiSection } from "./AiUi";
import { parseExtraJson, supportsChatParams, supportsThinking, type ThinkingMode } from "./params";

type AiParamEditorProps = {
  operation?: string | null;
  /** `defaults` = deployment; `overrides` = route (empty inherits). */
  mode: "defaults" | "overrides";
};

export function AiParamEditor({ operation, mode }: AiParamEditorProps) {
  const { t } = useTranslation();
  const watchedOperation = Form.useWatch("operation");
  const effectiveOperation = watchedOperation || operation || "chat";
  const showParams = supportsChatParams(effectiveOperation);
  const showThinking = supportsThinking(effectiveOperation);
  const thinkingMode = Form.useWatch("thinking_mode") as ThinkingMode | undefined;

  if (!showParams) {
    return (
      <AiSection
        title={
          mode === "defaults" ? t("ai.sectionDefaultParams") : t("ai.sectionParams")
        }
        description={t("ai.paramNotApplicable")}
      >
        <Typography.Text type="secondary">{t("ai.paramNotApplicableHint")}</Typography.Text>
      </AiSection>
    );
  }

  const thinkingOptions =
    mode === "overrides"
      ? [
          { value: "inherit", label: t("ai.paramInherit") },
          { value: "on", label: t("ai.thinkingOn") },
          { value: "off", label: t("ai.thinkingOff") },
        ]
      : [
          { value: "on", label: t("ai.thinkingOn") },
          { value: "off", label: t("ai.thinkingOff") },
        ];

  return (
    <AiSection
      title={
        mode === "defaults" ? t("ai.sectionDefaultParams") : t("ai.sectionParams")
      }
      description={
        mode === "defaults"
          ? t("ai.sectionDefaultParamsHint")
          : t("ai.sectionParamsHint")
      }
    >
      <Row gutter={16}>
        <Col xs={24} sm={12}>
          <Form.Item name="temperature" label={t("ai.temperature")}>
            <InputNumber
              data-testid="param-temperature"
              style={{ width: "100%" }}
              min={0}
              max={2}
              step={0.1}
              placeholder={mode === "overrides" ? t("ai.paramInherit") : undefined}
            />
          </Form.Item>
        </Col>
        <Col xs={24} sm={12}>
          <Form.Item name="max_output_tokens" label={t("ai.maxOutputTokens")}>
            <InputNumber
              data-testid="param-max-output-tokens"
              style={{ width: "100%" }}
              min={1}
              step={1}
              placeholder={mode === "overrides" ? t("ai.paramInherit") : undefined}
            />
          </Form.Item>
        </Col>
        <Col xs={24} sm={12}>
          <Form.Item name="top_p" label={t("ai.topP")}>
            <InputNumber
              data-testid="param-top-p"
              style={{ width: "100%" }}
              min={0}
              max={1}
              step={0.05}
              placeholder={mode === "overrides" ? t("ai.paramInherit") : undefined}
            />
          </Form.Item>
        </Col>
        <Col xs={24} sm={12}>
          <Form.Item name="seed" label={t("ai.seed")}>
            <InputNumber
              data-testid="param-seed"
              style={{ width: "100%" }}
              step={1}
              precision={0}
              placeholder={mode === "overrides" ? t("ai.paramInherit") : undefined}
            />
          </Form.Item>
        </Col>
        <Col span={24}>
          <Form.Item name="stop" label={t("ai.stopSequences")}>
            <Select
              mode="tags"
              data-testid="param-stop"
              tokenSeparators={[","]}
              placeholder={t("ai.stopSequencesHint")}
              options={[]}
            />
          </Form.Item>
        </Col>
      </Row>

      {showThinking ? (
        <Row gutter={16}>
          <Col xs={24} sm={12}>
            <Form.Item
              name="thinking_mode"
              label={t("ai.thinking")}
              initialValue={mode === "overrides" ? "inherit" : undefined}
            >
              <Select
                data-testid="param-thinking"
                options={thinkingOptions}
                placeholder={
                  mode === "overrides" ? t("ai.paramInherit") : t("ai.thinking")
                }
              />
            </Form.Item>
          </Col>
          {thinkingMode === "on" ? (
            <Col xs={24} sm={12}>
              <Form.Item name="thinking_effort" label={t("ai.thinkingEffort")}>
                <Select
                  allowClear
                  data-testid="param-thinking-effort"
                  placeholder={t("ai.thinkingEffortHint")}
                  options={[
                    { value: "low", label: t("ai.thinkingEffortLow") },
                    { value: "medium", label: t("ai.thinkingEffortMedium") },
                    { value: "high", label: t("ai.thinkingEffortHigh") },
                  ]}
                />
              </Form.Item>
            </Col>
          ) : null}
        </Row>
      ) : null}

      <Form.Item
        name="extra_json"
        label={t("ai.paramExtraJson")}
        extra={t("ai.paramExtraJsonHint")}
        rules={[
          {
            validator: async (_, value) => {
              const parsed = parseExtraJson(value);
              if (!parsed.ok) {
                throw new Error(t(`ai.paramExtraError.${parsed.error}`));
              }
            },
          },
        ]}
      >
        <Input.TextArea
          data-testid="param-extra-json"
          rows={4}
          placeholder='{"custom_key": true}'
          spellCheck={false}
        />
      </Form.Item>
    </AiSection>
  );
}
