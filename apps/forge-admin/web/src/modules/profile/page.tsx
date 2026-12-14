import { LockOutlined, SafetyCertificateOutlined, UserOutlined } from "@ant-design/icons";
import { adminQueryKeys } from "@/core/query/keys";
import { queryPolicy } from "@/core/query/policies";
import { useQuery } from "@tanstack/react-query";
import { useAuth } from "@/runtime/auth/auth-provider";
import {
  App,
  Avatar,
  Button,
  Card,
  Col,
  Descriptions,
  Form,
  Input,
  Modal,
  Popconfirm,
  Radio,
  Row,
  Select,
  Space,
  Table,
  Tag,
  Typography,
} from "antd";
import { useCallback, useState } from "react";
import { useTranslation } from "react-i18next";
import { DIALOG_WIDTHS } from "@/core/platform/dialogs";
import { AdminPage } from "@/ui/AdminPage";
import { authApi, client } from "@/runtime/forge-client";

type PasswordForm = { old_password: string; new_password: string; confirm: string };

type SecuritySurface = {
  grade?: string;
  admin_ux?: string;
  notes?: string;
  crate?: string;
};

type SecurityStatus = {
  totp_mfa?: SecuritySurface;
  webauthn?: SecuritySurface;
  api_keys?: SecuritySurface;
  oidc?: SecuritySurface;
  saml?: SecuritySurface;
  docs?: string;
};

type ApiKeyRow = {
  id: string;
  actor: string;
  scopes: string[];
  expires_at?: number | null;
  last_used_at?: number | null;
};

export default function ProfilePage() {
  const { t } = useTranslation();
  const { message, modal } = App.useApp();
  const { logout } = useAuth();
  const [saving, setSaving] = useState(false);
  const [enrollOpen, setEnrollOpen] = useState(false);
  const [keyOpen, setKeyOpen] = useState(false);
  const [keyMode, setKeyMode] = useState<"scoped" | "inherit">("scoped");
  const [keyScopes, setKeyScopes] = useState("");
  const [keyTtlDays, setKeyTtlDays] = useState<number | "never">(30);
  const [otpauth, setOtpauth] = useState<string | null>(null);
  const [recovery, setRecovery] = useState<string[]>([]);
  const [confirmCode, setConfirmCode] = useState("");
  const [form] = Form.useForm<PasswordForm>();

  const identityQuery = useQuery({
    queryKey: adminQueryKeys.profile.identity(),
    queryFn: () => authApi.me(true),
    ...queryPolicy.reference,
  });
  const deptsQuery = useQuery({
    queryKey: adminQueryKeys.profile.depts(),
    queryFn: () =>
      client
        .get<{ data: Array<{ id: string; name: string }> }>(
          "/admin/depts?pagination[page]=1&pagination[pageSize]=200",
        )
        .then((body) => body.data ?? []),
    ...queryPolicy.reference,
  });
  const rolesQuery = useQuery({
    queryKey: adminQueryKeys.profile.roles(),
    queryFn: () =>
      client
        .get<{ data: Array<{ id: string; name: string }> }>(
          "/admin/roles?pagination[page]=1&pagination[pageSize]=200",
        )
        .then((body) => body.data ?? []),
    ...queryPolicy.reference,
  });
  const securityQuery = useQuery({
    queryKey: adminQueryKeys.profile.security(),
    queryFn: () =>
      client
        .get<{ data: SecurityStatus }>("/admin/security/status")
        .then((body) => body.data ?? null),
    ...queryPolicy.reference,
  });
  const security = securityQuery.data ?? null;
  const totpWired = security?.totp_mfa?.admin_ux === "wired";
  const webauthnWired =
    security?.webauthn?.admin_ux === "wired" ||
    security?.webauthn?.admin_ux === "partial";
  const keysWired = security?.api_keys?.admin_ux === "wired";
  const mfaQuery = useQuery({
    queryKey: adminQueryKeys.profile.mfa(),
    queryFn: authApi.mfaStatus,
    enabled: totpWired || webauthnWired,
    ...queryPolicy.reference,
  });
  const keysQuery = useQuery({
    queryKey: adminQueryKeys.profile.apiKeys(),
    queryFn: authApi.listApiKeys,
    enabled: keysWired,
    ...queryPolicy.reference,
  });
  const { refetch: refetchMfa } = mfaQuery;
  const { refetch: refetchKeysQuery } = keysQuery;
  const me = identityQuery.data ?? null;
  const depts = Object.fromEntries(
    (deptsQuery.data ?? []).map((row) => [row.id, row.name]),
  );
  const roles = Object.fromEntries(
    (rolesQuery.data ?? []).map((row) => [row.id, row.name]),
  );
  const totpOn = Boolean(mfaQuery.data?.totp);
  const webauthnCreds = mfaQuery.data?.webauthn ?? [];
  const apiKeys = (keysQuery.data?.data ?? []) as ApiKeyRow[];
  const refreshMfa = useCallback(async () => {
    await refetchMfa();
  }, [refetchMfa]);
  const refreshKeys = useCallback(async () => {
    await refetchKeysQuery();
  }, [refetchKeysQuery]);

  const changePassword = async () => {
    const values = await form.validateFields();
    setSaving(true);
    try {
      await authApi.changePassword(values.old_password, values.new_password);
      message.success(t("auth.passwordChanged"));
      form.resetFields();
      logout();
    } catch (error) {
      message.error((error as Error).message);
    } finally {
      setSaving(false);
    }
  };

  const startTotpEnroll = async () => {
    try {
      const body = await authApi.totpEnroll();
      setOtpauth(body.otpauth_uri);
      setRecovery(body.recovery_codes ?? []);
      setConfirmCode("");
      setEnrollOpen(true);
    } catch (error) {
      message.error((error as Error).message);
    }
  };

  const confirmTotp = async () => {
    try {
      await authApi.totpConfirm(confirmCode.trim());
      message.success(t("profile.totpEnabled"));
      setEnrollOpen(false);
      void refreshMfa();
    } catch (error) {
      message.error((error as Error).message);
    }
  };

  const disableTotp = () => {
    modal.confirm({
      title: t("profile.totpDisable"),
      content: t("profile.totpDisableHint"),
      okText: t("profile.totpDisable"),
      okButtonProps: { danger: true },
      onOk: async () => {
        try {
          await authApi.totpDisable({});
          message.success(t("profile.totpDisabled"));
          void refreshMfa();
        } catch (error) {
          message.error((error as Error).message);
        }
      },
    });
  };

  const issueKey = async () => {
    try {
      const scopes =
        keyMode === "scoped"
          ? keyScopes
              .split(/[,\s]+/)
              .map((s) => s.trim())
              .filter(Boolean)
          : [];
      if (keyMode === "scoped" && scopes.length === 0) {
        message.error(t("profile.apiKeyScopesRequired"));
        return;
      }
      const expires_at =
        keyTtlDays === "never"
          ? undefined
          : Math.floor(Date.now() / 1000) + keyTtlDays * 86400;
      const issued = await authApi.issueApiKey({
        scopes,
        expires_at,
        inherit_permissions: keyMode === "inherit",
      });
      setKeyOpen(false);
      modal.success({
        title: t("profile.apiKeyIssued"),
        content: (
          <>
            {issued.warning ? (
              <Typography.Paragraph type="warning">{issued.warning}</Typography.Paragraph>
            ) : null}
            <Typography.Paragraph copyable>{issued.plaintext}</Typography.Paragraph>
          </>
        ),
      });
      void refreshKeys();
    } catch (error) {
      message.error((error as Error).message);
    }
  };

  const name = String(me?.username ?? "user");
  const roleIds = Array.isArray(me?.role_ids) ? me!.role_ids : [];
  const deptId = me?.dept_id ? String(me.dept_id) : "";
  const enrollWebauthnSoft = async () => {
    try {
      const body = await authApi.webauthnRegisterSoft();
      message.success(t("profile.webauthnEnrolled", { id: body.id }));
      void refreshMfa();
    } catch (error) {
      message.error((error as Error).message);
    }
  };

  return (
    <AdminPage title={t("profile.title")}>
      <Row gutter={[16, 16]}>
        <Col xs={24} lg={10}>
          <Card variant="borderless" className="fa-card fa-profile-card">
            <Space size={16} align="start">
              <Avatar size={64} icon={<UserOutlined />} className="fa-avatar" />
              <div>
                <Typography.Title level={4} style={{ margin: 0 }}>
                  {name}
                </Typography.Title>
                <Space size={6} wrap style={{ marginTop: 8 }}>
                  <Tag color="blue">{me?.status === "disabled" ? t("users.disabled") : t("users.active")}</Tag>
                  {deptId ? <Tag>{depts[deptId] ?? deptId}</Tag> : null}
                  {roleIds.map((id) => (
                    <Tag key={id} color="geekblue">
                      {roles[id] ?? id}
                    </Tag>
                  ))}
                </Space>
              </div>
            </Space>
            <Descriptions column={1} style={{ marginTop: 24 }} size="small">
              <Descriptions.Item label={t("profile.id")}>{me?.id ?? "-"}</Descriptions.Item>
              <Descriptions.Item label={t("auth.username")}>{name}</Descriptions.Item>
              <Descriptions.Item label={t("profile.dept")}>
                {deptId ? (depts[deptId] ?? deptId) : "-"}
              </Descriptions.Item>
              <Descriptions.Item label={t("profile.roles")}>
                {roleIds.length ? roleIds.map((id) => roles[id] ?? id).join(", ") : "-"}
              </Descriptions.Item>
              <Descriptions.Item label={t("layout.language")}>{me?.locale ?? "-"}</Descriptions.Item>
            </Descriptions>
          </Card>
        </Col>
        <Col xs={24} lg={14}>
          <Card
            variant="borderless"
            className="fa-card"
            title={
              <Space>
                <SafetyCertificateOutlined />
                {t("profile.security")}
              </Space>
            }
          >
            <Typography.Paragraph type="secondary">{t("profile.changeHint")}</Typography.Paragraph>
            <Form<PasswordForm>
              form={form}
              layout="vertical"
              style={{ maxWidth: DIALOG_WIDTHS.compactDetail }}
              requiredMark="optional"
            >
              <Form.Item
                name="old_password"
                label={t("auth.oldPassword")}
                rules={[{ required: true, message: t("auth.passwordRequired") }]}
              >
                <Input.Password prefix={<LockOutlined />} autoComplete="current-password" />
              </Form.Item>
              <Form.Item
                name="new_password"
                label={t("auth.newPassword")}
                rules={[
                  { required: true, message: t("auth.passwordRequired") },
                  { min: 8, message: t("users.passwordRule") },
                ]}
              >
                <Input.Password prefix={<LockOutlined />} autoComplete="new-password" />
              </Form.Item>
              <Form.Item
                name="confirm"
                label={t("common.confirm")}
                dependencies={["new_password"]}
                rules={[
                  { required: true, message: t("auth.passwordRequired") },
                  ({ getFieldValue }) => ({
                    validator(_, value) {
                      if (!value || getFieldValue("new_password") === value) return Promise.resolve();
                      return Promise.reject(new Error(t("errors.bad_request")));
                    },
                  }),
                ]}
              >
                <Input.Password prefix={<LockOutlined />} autoComplete="new-password" />
              </Form.Item>
              <Button type="primary" loading={saving} onClick={() => void changePassword()}>
                {t("auth.changePassword")}
              </Button>
            </Form>

            {totpWired ? (
              <div style={{ marginTop: 28 }}>
                <Typography.Title level={5} style={{ marginTop: 0 }}>
                  {t("profile.totp")}
                </Typography.Title>
                <Space>
                  <Tag color={totpOn ? "green" : "default"}>
                    {totpOn ? t("profile.totpOn") : t("profile.totpOff")}
                  </Tag>
                  {totpOn ? (
                    <Button danger onClick={disableTotp}>
                      {t("profile.totpDisable")}
                    </Button>
                  ) : (
                    <Button type="primary" onClick={() => void startTotpEnroll()}>
                      {t("profile.totpEnroll")}
                    </Button>
                  )}
                </Space>
              </div>
            ) : null}

            {webauthnWired ? (
              <div style={{ marginTop: 28 }}>
                <Space style={{ width: "100%", justifyContent: "space-between" }}>
                  <Typography.Title level={5} style={{ margin: 0 }}>
                    {t("profile.webauthn")}
                  </Typography.Title>
                  <Button onClick={() => void enrollWebauthnSoft()}>
                    {t("profile.webauthnEnrollSoft")}
                  </Button>
                </Space>
                <Typography.Paragraph type="secondary" style={{ marginTop: 8 }}>
                  {t("profile.webauthnHint")}
                </Typography.Paragraph>
                <Table
                  size="small"
                  rowKey="id"
                  pagination={false}
                  dataSource={webauthnCreds}
                  locale={{ emptyText: t("profile.webauthnEmpty") }}
                  columns={[
                    { title: "ID", dataIndex: "id", ellipsis: true },
                    {
                      title: t("profile.webauthnOrigin"),
                      dataIndex: "origin",
                      ellipsis: true,
                    },
                    {
                      title: t("common.operations"),
                      key: "actions",
                      render: (_, row) => (
                        <Popconfirm
                          title={`${t("profile.webauthnRevoke")}?`}
                          okText={t("profile.webauthnRevoke")}
                          okButtonProps={{ danger: true }}
                          onConfirm={() =>
                            authApi
                              .webauthnRevoke(row.id)
                              .then(() => {
                                message.success(t("profile.webauthnRevoked"));
                                void refreshMfa();
                              })
                              .catch((error: Error) => message.error(error.message))
                          }
                        >
                          <Button type="link" danger>
                            {t("profile.webauthnRevoke")}
                          </Button>
                        </Popconfirm>
                      ),
                    },
                  ]}
                />
              </div>
            ) : null}

            {keysWired ? (
              <div style={{ marginTop: 28 }}>
                <Space style={{ width: "100%", justifyContent: "space-between" }}>
                  <Typography.Title level={5} style={{ margin: 0 }}>
                    {t("profile.apiKeys")}
                  </Typography.Title>
                  <Button
                    onClick={() => {
                      setKeyMode("scoped");
                      setKeyScopes("");
                      setKeyTtlDays(30);
                      setKeyOpen(true);
                    }}
                  >
                    {t("profile.apiKeyIssue")}
                  </Button>
                </Space>
                <Typography.Paragraph type="secondary" style={{ marginTop: 8 }}>
                  {t("profile.apiKeyHint")}
                </Typography.Paragraph>
                <Table
                  style={{ marginTop: 12 }}
                  size="small"
                  rowKey="id"
                  pagination={false}
                  dataSource={apiKeys}
                  columns={[
                    { title: "ID", dataIndex: "id", ellipsis: true },
                    {
                      title: t("profile.apiKeyScopes"),
                      dataIndex: "scopes",
                      render: (scopes: string[]) =>
                        scopes?.length ? scopes.join(", ") : t("profile.apiKeyInherit"),
                    },
                    {
                      title: t("profile.expires"),
                      dataIndex: "expires_at",
                      render: (v: number | null | undefined) =>
                        v ? new Date(v * 1000).toLocaleString() : t("profile.apiKeyNoExpiry"),
                    },
                    {
                      title: t("common.operations"),
                      key: "actions",
                      render: (_, row) => (
                        <Popconfirm
                          title={`${t("profile.apiKeyRevoke")}?`}
                          okText={t("profile.apiKeyRevoke")}
                          okButtonProps={{ danger: true }}
                          onConfirm={() =>
                            authApi
                              .revokeApiKey(row.id)
                              .then(() => {
                                message.success(t("profile.apiKeyRevoked"));
                                void refreshKeys();
                              })
                              .catch((error: Error) => message.error(error.message))
                          }
                        >
                          <Button type="link" danger>
                            {t("profile.apiKeyRevoke")}
                          </Button>
                        </Popconfirm>
                      ),
                    },
                  ]}
                />
              </div>
            ) : null}

          </Card>
        </Col>
      </Row>

      <Modal
        open={keyOpen}
        title={t("profile.apiKeyIssue")}
        okText={t("profile.apiKeyIssue")}
        cancelText={t("common.cancel")}
        onOk={() => void issueKey()}
        onCancel={() => setKeyOpen(false)}
        destroyOnHidden
      >
        <Typography.Paragraph type="secondary">{t("profile.apiKeyHint")}</Typography.Paragraph>
        <Radio.Group
          value={keyMode}
          onChange={(e) => setKeyMode(e.target.value)}
          style={{ marginBottom: 12 }}
        >
          <Radio.Button value="scoped">{t("profile.apiKeyScoped")}</Radio.Button>
          <Radio.Button value="inherit">{t("profile.apiKeyInherit")}</Radio.Button>
        </Radio.Group>
        {keyMode === "scoped" ? (
          <Input.TextArea
            value={keyScopes}
            onChange={(e) => setKeyScopes(e.target.value)}
            placeholder={t("profile.apiKeyScopesPlaceholder")}
            rows={3}
            style={{ marginBottom: 12 }}
          />
        ) : (
          <Typography.Paragraph type="warning">{t("profile.apiKeyInheritWarn")}</Typography.Paragraph>
        )}
        <Select
          value={keyTtlDays}
          onChange={setKeyTtlDays}
          style={{ width: "100%" }}
          options={[
            { value: 7, label: t("profile.apiKeyTtlDays", { days: 7 }) },
            { value: 30, label: t("profile.apiKeyTtlDays", { days: 30 }) },
            { value: 90, label: t("profile.apiKeyTtlDays", { days: 90 }) },
            { value: "never", label: t("profile.apiKeyNoExpiry") },
          ]}
        />
      </Modal>

      <Modal
        open={enrollOpen}
        title={t("profile.totpEnroll")}
        okText={t("profile.totpConfirm")}
        cancelText={t("common.cancel")}
        onOk={() => void confirmTotp()}
        onCancel={() => setEnrollOpen(false)}
        destroyOnHidden
      >
        <Typography.Paragraph type="secondary">{t("profile.totpEnrollHint")}</Typography.Paragraph>
        {otpauth ? (
          <Typography.Paragraph copyable style={{ wordBreak: "break-all" }}>
            {otpauth}
          </Typography.Paragraph>
        ) : null}
        {recovery.length ? (
          <>
            <Typography.Text strong>{t("profile.totpRecovery")}</Typography.Text>
            <Typography.Paragraph copyable>{recovery.join("\n")}</Typography.Paragraph>
          </>
        ) : null}
        <Input
          value={confirmCode}
          onChange={(e) => setConfirmCode(e.target.value)}
          placeholder={t("auth.mfaCode")}
          autoComplete="one-time-code"
        />
      </Modal>
    </AdminPage>
  );
}
