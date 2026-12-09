import {
  CheckCircleOutlined,
  ClearOutlined,
  KeyOutlined,
  LinkOutlined,
  SafetyCertificateOutlined,
} from "@ant-design/icons";
import {
  Alert,
  App,
  Button,
  Descriptions,
  Form,
  Input,
  InputNumber,
  Popconfirm,
  Select,
  Switch,
  Tag,
  Typography,
} from "antd";
import { useEffect, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { formatDateTime } from "@/admin";
import { adminApi } from "@/forge-client";
import {
  buildProviderPayload,
  backendIdentityChanged,
  fieldVisible,
  fieldRequired,
  initialProviderValues,
  isExclusiveDefaultKind,
  localize,
  providerState,
  type ProviderCard,
  type ProviderField,
  type ProviderFormValues,
} from "./model";

const { Text, Paragraph } = Typography;

function humanizeOption(value: string): string {
  return value
    .replaceAll("_", " ")
    .replace(/\b\w/g, (letter) => letter.toUpperCase());
}

function FieldControl({
  field,
  placeholder,
}: {
  field: ProviderField;
  placeholder?: string;
}) {
  const { t } = useTranslation();
  if (field.control === "number") {
    return (
      <InputNumber
        min={1}
        max={65535}
        style={{ width: "100%" }}
        placeholder={placeholder || undefined}
      />
    );
  }
  if (field.control === "switch") {
    return <Switch />;
  }
  if (field.control === "select") {
    return (
      <Select
        allowClear={!field.required}
        placeholder={placeholder || undefined}
        options={field.options.map((value) => ({
          value,
          label: t(`integrations.option.${value}`, {
            defaultValue: humanizeOption(value),
          }),
        }))}
      />
    );
  }
  if (field.control === "textarea") {
    return <Input.TextArea rows={4} placeholder={placeholder || undefined} />;
  }
  if (field.control === "password") {
    return (
      <Input.Password
        autoComplete="new-password"
        placeholder={placeholder || undefined}
      />
    );
  }
  return (
    <Input
      type={
        field.control === "email"
          ? "email"
          : field.control === "url"
            ? "url"
            : "text"
      }
      placeholder={placeholder || undefined}
    />
  );
}

function fieldRules(
  field: ProviderField,
  configured: boolean,
  _cleared: boolean,
  values: Record<string, unknown>,
): Array<Record<string, unknown>> {
  const required = fieldRequired(field, values) && !(field.secret && configured);
  const rules: Array<Record<string, unknown>> = [];
  if (required) {
    rules.push({ required: true, message: "Required" });
  }
  if (field.control === "email") {
    rules.push({ type: "email" });
  }
  if (field.control === "url") {
    rules.push({ type: "url" });
  }
  return rules;
}

export function ProviderWorkbench({
  provider,
  onSaved,
  onDirtyChange,
  allowWrite,
}: {
  provider: ProviderCard;
  onSaved: () => Promise<void> | void;
  onDirtyChange?: (dirty: boolean) => void;
  allowWrite: boolean;
}) {
  const { t, i18n } = useTranslation();
  const { message, modal } = App.useApp();
  const [form] = Form.useForm<ProviderFormValues>();
  const watchedValues = (Form.useWatch([], form) ?? {}) as Record<string, unknown>;
  const [testTarget, setTestTarget] = useState("");
  const [clearedSecrets, setClearedSecrets] = useState<Set<string>>(new Set());
  const [saving, setSaving] = useState(false);
  const [testing, setTesting] = useState(false);
  const state = providerState(provider);
  const connection = provider.connection;
  const configuredSecrets = useMemo(
    () => new Set(connection?.secrets_configured ?? []),
    [connection?.secrets_configured],
  );
  const fields = provider.fields ?? [];
  // Keep catalog order so pairs like AppID/AppSecret stay adjacent.
  const formFields = fields.filter((field) => field.control !== "switch");
  const switches = fields.filter((field) => field.control === "switch");
  const visibleFormFields = formFields.filter((field) =>
    fieldVisible(field, watchedValues),
  );
  const visibleSwitches = switches.filter((field) =>
    fieldVisible(field, watchedValues),
  );
  const secretFields = fields.filter((field) => field.secret);
  const needsTarget = provider.kind === "email" || provider.kind === "sms";
  const exclusiveDefault = isExclusiveDefaultKind(provider.kind);
  const title = localize(provider.title, i18n.language, provider.provider_key);
  const description = localize(
    provider.description,
    i18n.language,
    t("integrations.providerFallbackDescription"),
  );

  useEffect(() => {
    form.setFieldsValue(initialProviderValues(provider));
    setClearedSecrets(new Set());
    setTestTarget("");
  }, [form, provider]);

  const save = async (thenTest = false, identityConfirmed = false) => {
    if (thenTest && needsTarget && !testTarget.trim()) {
      message.warning(t("integrations.testTargetRequired"));
      return false;
    }
    try {
      const values = await form.validateFields();
      if (!identityConfirmed && backendIdentityChanged(provider, values)) {
        modal.confirm({
          title: t("integrations.backendIdentityChangeTitle"),
          content: t("integrations.backendIdentityChangeBody"),
          okText: t("integrations.backendIdentityChangeConfirm"),
          cancelText: t("common.cancel"),
          okButtonProps: { danger: true },
          onOk: () => save(thenTest, true),
        });
        return false;
      }
      setSaving(true);
      const payload = buildProviderPayload(provider, values, clearedSecrets);
      await adminApi.integrations.put(provider.provider_key, payload);
      message.success(
        payload.enabled
          ? t(
              exclusiveDefault
                ? "integrations.savedAsDefault"
                : "integrations.savedAndEnabled",
              { name: title },
            )
          : t("integrations.saved"),
      );
      for (const field of secretFields) {
        form.setFieldValue(field.key, undefined);
      }
      setClearedSecrets(new Set());
      await onSaved();
      onDirtyChange?.(false);
      if (thenTest) {
        await runTest(true);
      }
      return true;
    } catch (error) {
      if (error && typeof error === "object" && "errorFields" in error) return false;
      message.error(error instanceof Error ? error.message : String(error));
      return false;
    } finally {
      setSaving(false);
    }
  };

  const runTest = async (justSaved = false) => {
    if (!justSaved && !connection) {
      message.warning(t("integrations.saveBeforeTest"));
      return;
    }
    if (needsTarget && !testTarget.trim()) {
      message.warning(t("integrations.testTargetRequired"));
      return;
    }
    setTesting(true);
    try {
      const result = await adminApi.integrations.test(provider.provider_key, {
        target: needsTarget ? testTarget.trim() : undefined,
      });
      if (result.ok) {
        message.success(
          provider.probe_mode === "validation"
            ? t("integrations.validationOk")
            : t("integrations.testOk"),
        );
      } else {
        message.error(result.error || t("integrations.testFail"));
      }
      await onSaved();
    } catch (error) {
      message.error(error instanceof Error ? error.message : String(error));
    } finally {
      setTesting(false);
    }
  };

  const disable = async () => {
    try {
      await adminApi.integrations.disable(provider.provider_key);
      message.success(
        t(exclusiveDefault ? "integrations.standbySaved" : "integrations.disabled"),
      );
      await onSaved();
    } catch (error) {
      message.error(error instanceof Error ? error.message : String(error));
    }
  };

  const probeHelp =
    provider.probe_mode === "delivery"
      ? t("integrations.probe.delivery")
      : provider.probe_mode === "connectivity"
        ? t("integrations.probe.connectivity")
        : t("integrations.probe.validation");

  return (
    <section className="fa-provider-workbench" aria-labelledby="provider-workbench-title">
      <header className="fa-provider-workbench-header">
        <div className="fa-provider-heading">
          <div className="fa-provider-title-row">
            <h2 id="provider-workbench-title">{title}</h2>
            <span className={`fa-config-state fa-config-state--${state.tone}`}>
              {t(state.labelKey)}
            </span>
            {connection?.enabled ? (
              <Tag color="processing">
                {t(
                  exclusiveDefault
                    ? "integrations.defaultProvider"
                    : "integrations.enabled",
                )}
              </Tag>
            ) : null}
          </div>
          <Paragraph className="fa-provider-description">{description}</Paragraph>
        </div>
        <div className="fa-provider-meta">
          <span>{provider.provider_key}</span>
          {connection?.source ? <span>{connection.source}</span> : null}
        </div>
      </header>

      {connection?.last_probe_error ? (
        <Alert
          type="error"
          showIcon
          message={t("integrations.lastFailure")}
          description={connection.last_probe_error}
        />
      ) : null}
      {connection?.status === "apply_error" ? (
        <Alert
          type="error"
          showIcon
          message={t("integrations.applyFailedTitle")}
          description={t("integrations.applyFailedBody")}
        />
      ) : null}

      <div className="fa-provider-status-rail" aria-label={t("integrations.statusDetails")}>
        <div>
          <KeyOutlined />
          <span>{t("integrations.credentialsStatus")}</span>
          <strong>
            {configuredSecrets.size > 0
              ? t("integrations.secretCount", { count: configuredSecrets.size })
              : t("integrations.notConfigured")}
          </strong>
        </div>
        <div>
          <SafetyCertificateOutlined />
          <span>{t("integrations.lastProbe")}</span>
          <strong>
            {formatDateTime(connection?.last_probe_at, i18n.language === "zh-CN" ? "zh-CN" : "en-US")}
          </strong>
        </div>
        <div>
          <CheckCircleOutlined />
          <span>{t("integrations.lastSecretRotated")}</span>
          <strong>
            {formatDateTime(
              connection?.last_secret_rotated_at,
              i18n.language === "zh-CN" ? "zh-CN" : "en-US",
            )}
          </strong>
        </div>
      </div>

      <Form
        form={form}
        className="fa-provider-form"
        layout="vertical"
        requiredMark="optional"
        disabled={!allowWrite}
        onValuesChange={() => onDirtyChange?.(true)}
      >
        <section className="fa-provider-form-section">
          <div className="fa-form-section-heading">
            <LinkOutlined />
            <div>
              <h3>{t("integrations.settingsSection")}</h3>
              <p>{t("integrations.settingsSectionHint")}</p>
            </div>
          </div>
          <div className="fa-config-field-grid">
            {visibleFormFields.map((field) => {
              const configured = configuredSecrets.has(field.key);
              const cleared = clearedSecrets.has(field.key);
              const help = localize(field.help, i18n.language, "");
              const secretExtra = field.secret ? (
                <span className="fa-secret-meta">
                  <Text type={configured && !cleared ? "success" : "secondary"}>
                    {cleared
                      ? t("integrations.secretPendingClear")
                      : configured
                        ? t("integrations.configured")
                        : t("integrations.notConfigured")}
                  </Text>
                  {configured ? (
                    cleared ? (
                      <Button
                        type="link"
                        size="small"
                        onClick={() => {
                          const next = new Set(clearedSecrets);
                          next.delete(field.key);
                          setClearedSecrets(next);
                        }}
                      >
                        {t("integrations.undoClear")}
                      </Button>
                    ) : (
                      <Button
                        type="link"
                        size="small"
                        icon={<ClearOutlined />}
                        onClick={() => {
                          const next = new Set(clearedSecrets);
                          next.add(field.key);
                          setClearedSecrets(next);
                          form.setFieldValue(field.key, undefined);
                        }}
                      >
                        {t("integrations.clearSecret")}
                      </Button>
                    )
                  ) : null}
                </span>
              ) : null;
              return (
                <Form.Item
                  key={field.key}
                  name={field.key}
                  className={
                    field.wide || field.control === "textarea" ? "is-wide" : undefined
                  }
                  label={localize(field.label, i18n.language, field.key)}
                  extra={
                    help || secretExtra ? (
                      <>
                        {help ? <span>{help}</span> : null}
                        {secretExtra}
                      </>
                    ) : undefined
                  }
                  rules={fieldRules(field, configured, cleared, watchedValues)}
                >
                  <FieldControl
                    field={field}
                    placeholder={localize(field.placeholder, i18n.language, "")}
                  />
                </Form.Item>
              );
            })}
            {visibleSwitches.map((field) => (
              <Form.Item
                key={field.key}
                name={field.key}
                valuePropName="checked"
                label={localize(field.label, i18n.language, field.key)}
                extra={localize(field.help, i18n.language, "") || undefined}
              >
                <Switch />
              </Form.Item>
            ))}
          </div>
        </section>

        <section className="fa-provider-verification">
          <div className="fa-form-section-heading">
            <SafetyCertificateOutlined />
            <div>
              <h3>{t("integrations.verificationSection")}</h3>
              <p>{probeHelp}</p>
            </div>
          </div>
          <div className="fa-verification-grid">
            <Form.Item
              label={t(
                exclusiveDefault
                  ? "integrations.defaultProviderSwitch"
                  : "integrations.enableProviderSwitch",
              )}
              extra={t(
                exclusiveDefault
                  ? "integrations.defaultProviderSwitchHint"
                  : "integrations.enableProviderSwitchHint",
              )}
            >
              <Form.Item name="enabled" valuePropName="checked" noStyle>
                <Switch />
              </Form.Item>
            </Form.Item>
            {needsTarget ? (
              <Form.Item
                label={t("integrations.testTarget")}
                extra={t("integrations.testTargetHint")}
                required
              >
                <Input
                  value={testTarget}
                  onChange={(event) => setTestTarget(event.target.value)}
                  placeholder={
                    provider.kind === "email"
                      ? t("integrations.testTargetEmailHint")
                      : t("integrations.testTargetSmsHint")
                  }
                />
              </Form.Item>
            ) : (
              <Descriptions
                className="fa-probe-summary"
                size="small"
                column={1}
                items={[
                  { key: "mode", label: t("integrations.probeMode"), children: probeHelp },
                  {
                    key: "result",
                    label: t("integrations.lastProbe"),
                    children: connection?.last_probe_error
                      ? connection.last_probe_error
                      : formatDateTime(
                          connection?.last_probe_at,
                          i18n.language === "zh-CN" ? "zh-CN" : "en-US",
                        ),
                  },
                ]}
              />
            )}
          </div>
        </section>
      </Form>

      <footer className="fa-provider-actions" data-testid="provider-actions">
        <div className="fa-provider-actions-left">
          {connection && allowWrite ? (
            <Button
              onClick={() => void runTest()}
              loading={testing}
              disabled={!connection.enabled}
            >
              {t("integrations.test")}
            </Button>
          ) : null}
          {connection?.enabled && allowWrite ? (
            <Popconfirm
              title={t("integrations.disableTitle", { name: title })}
              description={t(
                exclusiveDefault
                  ? "integrations.disableBody"
                  : "integrations.disableBodyConcurrent",
              )}
              okText={t(
                exclusiveDefault
                  ? "integrations.moveToStandby"
                  : "integrations.disable",
              )}
              okButtonProps={{ danger: true }}
              onConfirm={() => disable()}
            >
              <Button danger>{t("integrations.disable")}</Button>
            </Popconfirm>
          ) : null}
        </div>
        {allowWrite ? (
          <div className="fa-provider-actions-right">
            <Button onClick={() => void save(false)} loading={saving && !testing}>
              {t("integrations.save")}
            </Button>
            <Button
              type="primary"
              onClick={() => void save(true)}
              loading={saving && !testing}
            >
              {t("integrations.saveAndTest")}
            </Button>
          </div>
        ) : (
          <span className="fa-provider-readonly">{t("integrations.readOnly")}</span>
        )}
      </footer>
    </section>
  );
}
