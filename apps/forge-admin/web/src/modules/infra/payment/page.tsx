import { ReloadOutlined } from "@ant-design/icons";
import {
  App,
  Button,
  Card,
  Form,
  Input,
  Modal,
  Select,
  Switch,
  Table,
  Tabs,
  Tag,
  Typography,
} from "antd";
import { useIsFetching, useMutation, useQueryClient } from "@tanstack/react-query";
import { useCallback, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { AdminPage } from "@/ui/AdminPage";
import { adminApi } from "@/runtime/forge-client";
import { adminQueryKeys } from "@/core/query/keys";
import { useAsyncResource } from "@/runtime/use-async-resource";
import type {
  ApplyResponse,
  PaymentApplicationRow,
  PaymentBindingRow,
  PaymentMerchantRow,
  PaymentMethodRow,
  PaymentTrustKeyRow,
} from "@/core/http/payment-types";

type ApplicationForm = {
  id?: string;
  provider: string;
  app_type: string;
  provider_app_id: string;
  display_name: string;
  app_secret?: string;
  private_key?: string;
  enabled: boolean;
};

type MerchantForm = {
  id?: string;
  provider: string;
  provider_merchant_id: string;
  display_name: string;
  enabled: boolean;
  [secretField: string]: string | boolean | undefined;
};

type TrustKeyForm = {
  id?: string;
  provider: string;
  scope: string;
  scope_id?: string;
  key_id: string;
  secret_ref: string;
  enabled: boolean;
};

type BindingForm = {
  id?: string;
  public_id: string;
  application_id: string;
  merchant_credential_id: string;
  enabled: boolean;
};

type MethodForm = {
  id?: string;
  binding_id: string;
  scene: string;
  display_name: string;
  return_urls?: string;
  enabled: boolean;
};

const id = (prefix: string) =>
  `${prefix}_${globalThis.crypto?.randomUUID?.().replaceAll("-", "") ?? Date.now()}`;

function applyResult(
  message: { success: (text: string) => void; error: (text: string) => void },
  result: ApplyResponse<unknown>,
  appliedText: string,
  failedText: string,
) {
  if (result.apply_status?.status === "apply_error") {
    message.error(result.apply_status.message ?? failedText);
  } else {
    message.success(appliedText);
  }
}

function useProviderOptions() {
  const { t } = useTranslation();
  return useMemo(
    () => [
      { value: "wechat", label: t("payment.provider.wechat") },
      { value: "alipay", label: t("payment.provider.alipay") },
    ],
    [t],
  );
}

function ApplicationsPanel() {
  const { t } = useTranslation();
  const { message } = App.useApp();
  const queryClient = useQueryClient();
  const [form] = Form.useForm<ApplicationForm>();
  const [open, setOpen] = useState(false);
  const [editing, setEditing] = useState(false);
  const providerOptions = useProviderOptions();
  const appTypeOptions = useMemo(
    () => [
      { value: "wechat_mnp", label: t("payment.apps.appTypes.wechat_mnp") },
      { value: "wechat_oa", label: t("payment.apps.appTypes.wechat_oa") },
      { value: "wechat_app", label: t("payment.apps.appTypes.wechat_app") },
      { value: "alipay_app", label: t("payment.apps.appTypes.alipay_app") },
    ],
    [t],
  );
  const resource = useAsyncResource(
    adminQueryKeys.payment.applications(),
    useCallback(async () => {
      const result = await adminApi.payment.applications();
      return result.data ?? [];
    }, []),
    [] as PaymentApplicationRow[],
    { onError: message.error },
  );
  const save = useMutation({
    mutationFn: async (values: ApplicationForm) => {
      const appId = String(values.id ?? id("app"));
      const secrets: Record<string, string> = {};
      if (values.app_secret) secrets.app_secret = String(values.app_secret);
      if (values.private_key) secrets.private_key = String(values.private_key);
      const result = await adminApi.payment.putApplication(appId, {
        provider: values.provider,
        app_type: values.app_type,
        app_id: values.provider_app_id,
        display_name: values.display_name,
        enabled: Boolean(values.enabled),
        secrets,
      });
      return result;
    },
    onSuccess: async (result) => {
      applyResult(
        message,
        result,
        t("payment.messages.applied"),
        t("payment.messages.applyFailed"),
      );
      setOpen(false);
      await queryClient.invalidateQueries({ queryKey: adminQueryKeys.payment.applications() });
    },
    onError: (error) => message.error(error instanceof Error ? error.message : String(error)),
  });

  const edit = (row?: PaymentApplicationRow) => {
    form.resetFields();
    form.setFieldsValue(
      row
        ? {
            id: row.id,
            provider: row.provider,
            app_type: row.app_type,
            provider_app_id: row.app_id,
            display_name: row.display_name,
            enabled: row.enabled,
          }
        : { provider: "wechat", app_type: "wechat_mnp", enabled: true },
    );
    setEditing(Boolean(row));
    setOpen(true);
  };

  return (
    <Card
      className="fa-card fa-table-card"
      title={t("payment.apps.title")}
      extra={<Button onClick={() => edit()}>{t("payment.apps.newAction")}</Button>}
    >
      <Typography.Paragraph type="secondary">
        {t("payment.apps.hint")}
      </Typography.Paragraph>
      <Table<PaymentApplicationRow>
        className="fa-protable"
        scroll={{ x: "max-content" }}
        rowKey="id"
        loading={resource.loading}
        dataSource={resource.data}
        pagination={false}
        columns={[
          { title: t("payment.apps.columns.application"), dataIndex: "display_name" },
          {
            title: t("payment.apps.columns.provider"),
            dataIndex: "provider",
            render: (v) => (
              <Tag>{t(`payment.provider.${String(v)}`, { defaultValue: String(v) })}</Tag>
            ),
          },
          { title: t("payment.apps.columns.type"), dataIndex: "app_type" },
          { title: t("payment.apps.columns.appId"), dataIndex: "app_id" },
          {
            title: t("payment.apps.columns.enabled"),
            dataIndex: "enabled",
            render: (v) => (v ? t("common.yes") : t("common.no")),
          },
          {
            title: "",
            width: 90,
            render: (_, row) => (
              <Button type="link" onClick={() => edit(row)}>
                {t("common.edit")}
              </Button>
            ),
          },
        ]}
      />
      <Modal
        title={t("payment.apps.modal")}
        open={open}
        onCancel={() => setOpen(false)}
        onOk={() => form.submit()}
        confirmLoading={save.isPending}
        forceRender
      >
        <Form form={form} layout="vertical" onFinish={(values) => save.mutate(values)} requiredMark="optional">
          <Form.Item
            name="provider"
            label={t("payment.apps.form.provider")}
            rules={[{ required: true }]}
          >
            <Select options={providerOptions} disabled={editing} />
          </Form.Item>
          <Form.Item
            name="app_type"
            label={t("payment.apps.form.appType")}
            rules={[{ required: true }]}
          >
            <Select options={appTypeOptions} disabled={editing} />
          </Form.Item>
          <Form.Item
            name="provider_app_id"
            label={t("payment.apps.form.appId")}
            rules={[{ required: true }]}
          >
            <Input autoComplete="off" disabled={editing} />
          </Form.Item>
          <Form.Item
            name="display_name"
            label={t("payment.apps.form.displayName")}
            rules={[{ required: true }]}
          >
            <Input />
          </Form.Item>
          <Form.Item name="app_secret" label={t("payment.apps.form.secret")}>
            <Input.Password placeholder={t("payment.apps.form.secretPlaceholder")} />
          </Form.Item>
          <Form.Item name="private_key" label={t("payment.apps.form.privateKey")}>
            <Input.Password placeholder={t("payment.apps.form.privateKeyPlaceholder")} />
          </Form.Item>
          <Form.Item
            name="enabled"
            label={t("payment.apps.form.enabled")}
            valuePropName="checked"
          >
            <Switch />
          </Form.Item>
        </Form>
      </Modal>
    </Card>
  );
}

function MerchantsPanel() {
  const { t } = useTranslation();
  const { message } = App.useApp();
  const queryClient = useQueryClient();
  const [form] = Form.useForm<MerchantForm>();
  const [open, setOpen] = useState(false);
  const [editing, setEditing] = useState(false);
  const providerOptions = useProviderOptions();
  const secretFieldLabels = useMemo(
    () => [
      ["private_key", t("payment.merchants.secretLabels.private_key")],
      ["cert_serial", t("payment.merchants.secretLabels.cert_serial")],
      ["api_v3_key", t("payment.merchants.secretLabels.api_v3_key")],
      ["app_cert_sn", t("payment.merchants.secretLabels.app_cert_sn")],
      ["root_cert_sn", t("payment.merchants.secretLabels.root_cert_sn")],
      ["platform_public_key", t("payment.merchants.secretLabels.platform_public_key")],
      ["alipay_public_key", t("payment.merchants.secretLabels.alipay_public_key")],
      ["alipay_sandbox", t("payment.merchants.secretLabels.alipay_sandbox")],
      ["alipay_gateway_url", t("payment.merchants.secretLabels.alipay_gateway_url")],
    ],
    [t],
  );
  const resource = useAsyncResource(
    adminQueryKeys.payment.merchants(),
    useCallback(async () => {
      const result = await adminApi.payment.merchants();
      return result.data;
    }, []),
    [] as PaymentMerchantRow[],
    { onError: message.error },
  );
  const save = useMutation({
    mutationFn: async (values: MerchantForm) => {
      const merchantId = String(values.id ?? id("merchant"));
      const secrets: Record<string, string> = {};
      for (const [field] of secretFieldLabels) {
        if (values[field]) secrets[field] = String(values[field]);
      }
      const result = await adminApi.payment.putMerchant(merchantId, {
        provider: values.provider,
        merchant_id: values.provider_merchant_id,
        display_name: values.display_name,
        enabled: Boolean(values.enabled),
        secrets,
      });
      return result;
    },
    onSuccess: async (result) => {
      applyResult(
        message,
        result,
        t("payment.messages.applied"),
        t("payment.messages.applyFailed"),
      );
      setOpen(false);
      await queryClient.invalidateQueries({ queryKey: adminQueryKeys.payment.merchants() });
      await queryClient.invalidateQueries({ queryKey: adminQueryKeys.payment.trustKeys() });
    },
    onError: (error) => message.error(error instanceof Error ? error.message : String(error)),
  });

  const edit = (row?: PaymentMerchantRow) => {
    form.resetFields();
    form.setFieldsValue(
      row
        ? {
            id: row.id,
            provider: row.provider,
            provider_merchant_id: row.merchant_id,
            display_name: row.display_name,
            enabled: row.enabled,
          }
        : { provider: "wechat", enabled: true },
    );
    setEditing(Boolean(row));
    setOpen(true);
  };

  return (
    <Card
      className="fa-card fa-table-card"
      title={t("payment.merchants.title")}
      extra={<Button onClick={() => edit()}>{t("payment.merchants.newAction")}</Button>}
    >
      <Typography.Paragraph type="secondary">
        {t("payment.merchants.hint")}
      </Typography.Paragraph>
      <Table<PaymentMerchantRow>
        className="fa-protable"
        scroll={{ x: "max-content" }}
        rowKey="id"
        loading={resource.loading}
        dataSource={resource.data}
        pagination={false}
        columns={[
          { title: t("payment.merchants.columns.merchant"), dataIndex: "display_name" },
          {
            title: t("payment.merchants.columns.provider"),
            dataIndex: "provider",
            render: (v) => (
              <Tag>{t(`payment.provider.${String(v)}`, { defaultValue: String(v) })}</Tag>
            ),
          },
          { title: t("payment.merchants.columns.merchantId"), dataIndex: "merchant_id" },
          {
            title: t("payment.merchants.columns.connection"),
            dataIndex: "connection_id",
            ellipsis: true,
          },
          {
            title: t("payment.merchants.columns.enabled"),
            dataIndex: "enabled",
            render: (v) => (v ? t("common.yes") : t("common.no")),
          },
          {
            title: "",
            width: 90,
            render: (_, row) => (
              <Button type="link" onClick={() => edit(row)}>
                {t("common.edit")}
              </Button>
            ),
          },
        ]}
      />
      <Modal
        title={t("payment.merchants.modal")}
        open={open}
        onCancel={() => setOpen(false)}
        onOk={() => form.submit()}
        confirmLoading={save.isPending}
        forceRender
      >
        <Form form={form} layout="vertical" onFinish={(values) => save.mutate(values)} requiredMark="optional">
          <Form.Item
            name="provider"
            label={t("payment.merchants.form.provider")}
            rules={[{ required: true }]}
          >
            <Select options={providerOptions} disabled={editing} />
          </Form.Item>
          <Form.Item
            name="provider_merchant_id"
            label={t("payment.merchants.form.merchantId")}
            rules={[{ required: true }]}
          >
            <Input autoComplete="off" disabled={editing} />
          </Form.Item>
          <Form.Item
            name="display_name"
            label={t("payment.merchants.form.displayName")}
            rules={[{ required: true }]}
          >
            <Input />
          </Form.Item>
          {secretFieldLabels.map(([field, label]) => (
            <Form.Item
              key={field}
              name={field}
              label={`${label}${t("payment.merchants.writeOnly")}`}
            >
              <Input.Password placeholder={t("payment.merchants.secretPlaceholder")} />
            </Form.Item>
          ))}
          <Form.Item
            name="enabled"
            label={t("payment.merchants.form.enabled")}
            valuePropName="checked"
          >
            <Switch />
          </Form.Item>
        </Form>
      </Modal>
    </Card>
  );
}

function TrustKeysPanel() {
  const { t } = useTranslation();
  const { message } = App.useApp();
  const queryClient = useQueryClient();
  const [form] = Form.useForm<TrustKeyForm>();
  const [open, setOpen] = useState(false);
  const providerOptions = useProviderOptions();
  const scopeOptions = useMemo(
    () => [
      { value: "provider", label: t("payment.trustKeys.scopes.provider") },
      { value: "application", label: t("payment.trustKeys.scopes.application") },
      { value: "merchant", label: t("payment.trustKeys.scopes.merchant") },
    ],
    [t],
  );
  const merchants = useAsyncResource(
    adminQueryKeys.payment.merchants(),
    useCallback(async () => (await adminApi.payment.merchants()).data, []),
    [] as PaymentMerchantRow[],
    { onError: message.error },
  );
  const applications = useAsyncResource(
    adminQueryKeys.payment.applications(),
    useCallback(async () => (await adminApi.payment.applications()).data, []),
    [] as PaymentApplicationRow[],
    { onError: message.error },
  );
  const resource = useAsyncResource(
    adminQueryKeys.payment.trustKeys(),
    useCallback(async () => (await adminApi.payment.trustKeys()).data, []),
    [] as PaymentTrustKeyRow[],
    { onError: message.error },
  );
  const save = useMutation({
    mutationFn: async (values: TrustKeyForm) => {
      const result = await adminApi.payment.putTrustKey(String(values.id ?? id("trust")), {
        provider: values.provider,
        scope: values.scope,
        scope_id: values.scope_id || null,
        key_id: values.key_id,
        secret_ref: values.secret_ref,
        valid_from_unix: Math.floor(Date.now() / 1000),
        valid_until_unix: null,
        enabled: Boolean(values.enabled),
      });
      return result;
    },
    onSuccess: async (result) => {
      applyResult(
        message,
        result,
        t("payment.messages.applied"),
        t("payment.messages.applyFailed"),
      );
      setOpen(false);
      await queryClient.invalidateQueries({ queryKey: adminQueryKeys.payment.trustKeys() });
    },
    onError: (error) => message.error(error instanceof Error ? error.message : String(error)),
  });

  return (
    <Card
      className="fa-card fa-table-card"
      title={t("payment.trustKeys.title")}
      extra={
        <Button
          onClick={() => {
            form.resetFields();
            form.setFieldsValue({ provider: "wechat", scope: "merchant", enabled: true });
            setOpen(true);
          }}
        >
          {t("payment.trustKeys.newAction")}
        </Button>
      }
    >
      <Table<PaymentTrustKeyRow>
        className="fa-protable"
        scroll={{ x: "max-content" }}
        rowKey="id"
        loading={resource.loading}
        dataSource={resource.data}
        pagination={false}
        columns={[
          { title: t("payment.trustKeys.columns.provider"), dataIndex: "provider" },
          { title: t("payment.trustKeys.columns.scope"), dataIndex: "scope" },
          { title: t("payment.trustKeys.columns.scopeId"), dataIndex: "scope_id" },
          { title: t("payment.trustKeys.columns.keyId"), dataIndex: "key_id" },
          {
            title: t("payment.trustKeys.columns.secretRef"),
            dataIndex: "secret_ref",
            ellipsis: true,
          },
          {
            title: t("payment.trustKeys.columns.enabled"),
            dataIndex: "enabled",
            render: (v) => (v ? t("common.yes") : t("common.no")),
          },
        ]}
      />
      <Modal
        title={t("payment.trustKeys.modal")}
        open={open}
        onCancel={() => setOpen(false)}
        onOk={() => form.submit()}
        confirmLoading={save.isPending}
        forceRender
      >
        <Form form={form} layout="vertical" onFinish={(values) => save.mutate(values)} requiredMark="optional">
          <Form.Item
            name="provider"
            label={t("payment.trustKeys.form.provider")}
            rules={[{ required: true }]}
          >
            <Select options={providerOptions} />
          </Form.Item>
          <Form.Item
            name="scope"
            label={t("payment.trustKeys.form.scope")}
            rules={[{ required: true }]}
          >
            <Select
              options={scopeOptions}
              onChange={() => form.setFieldValue("scope_id", undefined)}
            />
          </Form.Item>
          <Form.Item noStyle shouldUpdate={(prev, next) => prev.scope !== next.scope}>
            {({ getFieldValue }) => {
              const scope = getFieldValue("scope") as string | undefined;
              if (scope !== "application" && scope !== "merchant") return null;
              const options =
                scope === "application"
                  ? applications.data.map((row) => ({
                      value: row.id,
                      label: `${row.display_name} (${row.app_id})`,
                    }))
                  : merchants.data.map((row) => ({
                      value: row.id,
                      label: `${row.display_name} (${row.merchant_id})`,
                    }));
              return (
                <Form.Item
                  name="scope_id"
                  label={t("payment.trustKeys.form.scopeId")}
                  rules={[{ required: true }]}
                >
                  <Select
                    allowClear
                    showSearch
                    optionFilterProp="label"
                    options={options}
                    placeholder={t("common.select")}
                  />
                </Form.Item>
              );
            }}
          </Form.Item>
          <Form.Item
            name="merchant_connection"
            label={t("payment.trustKeys.form.merchantConnection")}
            tooltip={t("payment.trustKeys.form.merchantConnectionTooltip")}
          >
            <Select
              allowClear
              options={merchants.data
                .filter((row) => row.connection_id)
                .map((row) => ({
                  value: String(row.connection_id),
                  label: `${row.display_name} (${row.merchant_id})`,
                }))}
              onChange={(value) => {
                const merchant = merchants.data.find((row) => row.connection_id === value);
                if (!merchant) return;
                form.setFieldsValue({
                  provider: merchant.provider,
                  scope: "merchant",
                  scope_id: merchant.id,
                  secret_ref: `${merchant.connection_id}:platform_public_key`,
                });
              }}
            />
          </Form.Item>
          <Form.Item
            name="key_id"
            label={t("payment.trustKeys.form.keyId")}
            rules={[{ required: true }]}
          >
            <Input />
          </Form.Item>
          <Form.Item
            name="secret_ref"
            label={t("payment.trustKeys.form.secretRef")}
            rules={[{ required: true }]}
          >
            <Input placeholder={t("payment.trustKeys.form.secretRefPlaceholder")} />
          </Form.Item>
          <Form.Item
            name="enabled"
            label={t("payment.trustKeys.form.enabled")}
            valuePropName="checked"
          >
            <Switch />
          </Form.Item>
        </Form>
      </Modal>
    </Card>
  );
}

function BindingsPanel() {
  const { t } = useTranslation();
  const { message } = App.useApp();
  const queryClient = useQueryClient();
  const [form] = Form.useForm<BindingForm>();
  const [open, setOpen] = useState(false);
  const [editing, setEditing] = useState(false);
  const apps = useAsyncResource(
    adminQueryKeys.payment.applications(),
    useCallback(async () => (await adminApi.payment.applications()).data, []),
    [] as PaymentApplicationRow[],
    { onError: message.error },
  );
  const merchants = useAsyncResource(
    adminQueryKeys.payment.merchants(),
    useCallback(async () => (await adminApi.payment.merchants()).data, []),
    [] as PaymentMerchantRow[],
    { onError: message.error },
  );
  const resource = useAsyncResource(
    adminQueryKeys.payment.bindings(),
    useCallback(async () => (await adminApi.payment.bindings()).data, []),
    [] as PaymentBindingRow[],
    { onError: message.error },
  );
  const save = useMutation({
    mutationFn: async (values: BindingForm) => {
      const result = await adminApi.payment.putBinding(String(values.id ?? id("binding")), {
        public_id: values.public_id,
        application_id: values.application_id,
        merchant_credential_id: values.merchant_credential_id,
        enabled: Boolean(values.enabled),
      });
      return result;
    },
    onSuccess: async (result) => {
      applyResult(
        message,
        result,
        t("payment.messages.applied"),
        t("payment.messages.applyFailed"),
      );
      setOpen(false);
      await queryClient.invalidateQueries({ queryKey: adminQueryKeys.payment.bindings() });
    },
    onError: (error) => message.error(error instanceof Error ? error.message : String(error)),
  });

  const edit = (row?: PaymentBindingRow) => {
    form.resetFields();
    form.setFieldsValue(
      row
        ? {
            id: row.id,
            public_id: row.public_id,
            application_id: row.application_id,
            merchant_credential_id: row.merchant_credential_id,
            enabled: row.enabled,
          }
        : { enabled: true },
    );
    setEditing(Boolean(row));
    setOpen(true);
  };

  return (
    <Card
      className="fa-card fa-table-card"
      title={t("payment.bindings.title")}
      extra={<Button onClick={() => edit()}>{t("payment.bindings.newAction")}</Button>}
    >
      <Typography.Paragraph type="secondary">
        {t("payment.bindings.hint")}
      </Typography.Paragraph>
      <Table<PaymentBindingRow>
        className="fa-protable"
        scroll={{ x: "max-content" }}
        rowKey="id"
        loading={resource.loading}
        dataSource={resource.data}
        pagination={false}
        columns={[
          { title: t("payment.bindings.columns.application"), dataIndex: "application_id" },
          {
            title: t("payment.bindings.columns.merchantCredential"),
            dataIndex: "merchant_credential_id",
          },
          { title: t("payment.bindings.columns.publicId"), dataIndex: "public_id" },
          {
            title: t("payment.bindings.columns.enabled"),
            dataIndex: "enabled",
            render: (v) => (v ? t("common.yes") : t("common.no")),
          },
          {
            title: "",
            width: 90,
            render: (_, row) => (
              <Button type="link" onClick={() => edit(row)}>
                {t("common.edit")}
              </Button>
            ),
          },
        ]}
      />
      <Modal
        title={t("payment.bindings.modal")}
        open={open}
        onCancel={() => setOpen(false)}
        onOk={() => form.submit()}
        confirmLoading={save.isPending}
        forceRender
      >
        <Form form={form} layout="vertical" onFinish={(values) => save.mutate(values)} requiredMark="optional">
          <Form.Item
            name="public_id"
            label={t("payment.bindings.form.publicId")}
            rules={[{ required: true }]}
          >
            <Input disabled={editing} />
          </Form.Item>
          <Form.Item
            name="application_id"
            label={t("payment.bindings.form.application")}
            rules={[{ required: true }]}
          >
            <Select
              disabled={editing}
              options={apps.data.map((row) => ({
                value: row.id,
                label: `${row.display_name} (${row.app_id})`,
              }))}
            />
          </Form.Item>
          <Form.Item
            name="merchant_credential_id"
            label={t("payment.bindings.form.merchantCredential")}
            rules={[{ required: true }]}
          >
            <Select
              disabled={editing}
              options={merchants.data.map((row) => ({
                value: row.id,
                label: `${row.display_name} (${row.merchant_id})`,
              }))}
            />
          </Form.Item>
          <Form.Item
            name="enabled"
            label={t("payment.bindings.form.enabled")}
            valuePropName="checked"
          >
            <Switch />
          </Form.Item>
        </Form>
      </Modal>
    </Card>
  );
}

function MethodsPanel() {
  const { t } = useTranslation();
  const { message } = App.useApp();
  const queryClient = useQueryClient();
  const [form] = Form.useForm<MethodForm>();
  const [open, setOpen] = useState(false);
  const [editing, setEditing] = useState(false);
  const sceneOptions = useMemo(
    () =>
      [
        "wechat_native",
        "wechat_jsapi",
        "wechat_mini_program",
        "wechat_app",
        "wechat_h5",
        "alipay_page",
        "alipay_wap",
        "alipay_app",
        "alipay_mini_program",
      ].map((value) => ({
        value,
        label: t(`payment.methods.scenes.${value}`),
      })),
    [t],
  );
  const bindings = useAsyncResource(
    adminQueryKeys.payment.bindings(),
    useCallback(async () => (await adminApi.payment.bindings()).data, []),
    [] as PaymentBindingRow[],
    { onError: message.error },
  );
  const resource = useAsyncResource(
    adminQueryKeys.payment.methods(),
    useCallback(async () => (await adminApi.payment.methods()).data, []),
    [] as PaymentMethodRow[],
    { onError: message.error },
  );
  const save = useMutation({
    mutationFn: async (values: MethodForm) => {
      const result = await adminApi.payment.putMethod(String(values.id ?? id("method")), {
        binding_id: values.binding_id,
        provider: String(values.scene).startsWith("alipay") ? "alipay" : "wechat",
        scene: values.scene,
        display_name: values.display_name,
        allowed_return_urls: String(values.return_urls ?? "")
          .split(/\r?\n/)
          .map((value) => value.trim())
          .filter(Boolean),
        enabled: Boolean(values.enabled),
      });
      return result;
    },
    onSuccess: async (result) => {
      applyResult(
        message,
        result,
        t("payment.messages.applied"),
        t("payment.messages.applyFailed"),
      );
      setOpen(false);
      await queryClient.invalidateQueries({ queryKey: adminQueryKeys.payment.methods() });
    },
    onError: (error) => message.error(error instanceof Error ? error.message : String(error)),
  });

  const edit = (row?: PaymentMethodRow) => {
    form.resetFields();
    form.setFieldsValue(
      row
        ? {
            id: row.id,
            binding_id: row.binding_id,
            scene: row.scene,
            display_name: row.display_name,
            return_urls: row.allowed_return_urls.join("\n"),
            enabled: row.enabled,
          }
        : { enabled: true },
    );
    setEditing(Boolean(row));
    setOpen(true);
  };

  return (
    <Card
      className="fa-card fa-table-card"
      title={t("payment.methods.title")}
      extra={<Button onClick={() => edit()}>{t("payment.methods.newAction")}</Button>}
    >
      <Table<PaymentMethodRow>
        className="fa-protable"
        scroll={{ x: "max-content" }}
        rowKey="id"
        loading={resource.loading}
        dataSource={resource.data}
        pagination={false}
        columns={[
          { title: t("payment.methods.columns.method"), dataIndex: "display_name" },
          {
            title: t("payment.methods.columns.provider"),
            dataIndex: "provider",
            render: (v) => (
              <Tag>{t(`payment.provider.${String(v)}`, { defaultValue: String(v) })}</Tag>
            ),
          },
          { title: t("payment.methods.columns.scene"), dataIndex: "scene" },
          { title: t("payment.methods.columns.binding"), dataIndex: "binding_id" },
          {
            title: t("payment.methods.columns.enabled"),
            dataIndex: "enabled",
            render: (v) => (v ? t("common.yes") : t("common.no")),
          },
          {
            title: "",
            width: 90,
            render: (_, row) => (
              <Button type="link" onClick={() => edit(row)}>
                {t("common.edit")}
              </Button>
            ),
          },
        ]}
      />
      <Modal
        title={t("payment.methods.modal")}
        open={open}
        onCancel={() => setOpen(false)}
        onOk={() => form.submit()}
        confirmLoading={save.isPending}
        forceRender
      >
        <Form form={form} layout="vertical" onFinish={(values) => save.mutate(values)} requiredMark="optional">
          <Form.Item
            name="binding_id"
            label={t("payment.methods.form.binding")}
            rules={[{ required: true }]}
          >
            <Select
              disabled={editing}
              options={bindings.data.map((row) => ({
                value: row.id,
                label: `${row.public_id} (${row.application_id})`,
              }))}
            />
          </Form.Item>
          <Form.Item
            name="scene"
            label={t("payment.methods.form.scene")}
            rules={[{ required: true }]}
          >
            <Select options={sceneOptions} disabled={editing} />
          </Form.Item>
          <Form.Item
            name="display_name"
            label={t("payment.methods.form.displayName")}
            rules={[{ required: true }]}
          >
            <Input />
          </Form.Item>
          <Form.Item name="return_urls" label={t("payment.methods.form.returnUrls")}>
            <Input.TextArea rows={4} />
          </Form.Item>
          <Form.Item
            name="enabled"
            label={t("payment.methods.form.enabled")}
            valuePropName="checked"
          >
            <Switch />
          </Form.Item>
        </Form>
      </Modal>
    </Card>
  );
}

export default function PaymentConfigPage() {
  const { t } = useTranslation();
  const queryClient = useQueryClient();
  const fetching = useIsFetching({ queryKey: adminQueryKeys.payment.all() }) > 0;
  return (
    <AdminPage
      title={t("payment.configTitle")}
      extra={
        <Button
          icon={<ReloadOutlined />}
          loading={fetching}
          onClick={() =>
            void queryClient.invalidateQueries({ queryKey: adminQueryKeys.payment.all() })
          }
        >
          {t("common.refresh")}
        </Button>
      }
    >
      <Tabs
        items={[
          {
            key: "applications",
            label: t("payment.apps.tab"),
            children: <ApplicationsPanel />,
          },
          {
            key: "merchants",
            label: t("payment.merchants.tab"),
            children: <MerchantsPanel />,
          },
          {
            key: "trust",
            label: t("payment.trustKeys.tab"),
            children: <TrustKeysPanel />,
          },
          {
            key: "bindings",
            label: t("payment.bindings.tab"),
            children: <BindingsPanel />,
          },
          {
            key: "methods",
            label: t("payment.methods.tab"),
            children: <MethodsPanel />,
          },
        ]}
      />
    </AdminPage>
  );
}
