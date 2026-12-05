import { LockOutlined, SafetyCertificateOutlined, UserOutlined } from "@ant-design/icons";
import type { Identity } from "@/admin";
import { PageContainer } from "@ant-design/pro-components";
import { useLogout } from "@refinedev/core";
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
  Row,
  Space,
  Table,
  Tag,
  Typography,
} from "antd";
import { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { authApi, client } from "../forge-client";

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

function gradeColor(grade?: string): string {
  switch (grade) {
    case "stable":
      return "green";
    case "beta":
      return "gold";
    case "experimental":
      return "orange";
    default:
      return "default";
  }
}

export function ProfilePage() {
  const { t } = useTranslation();
  const { message, modal } = App.useApp();
  const { mutate: logout } = useLogout();
  const [me, setMe] = useState<Identity | null>(null);
  const [depts, setDepts] = useState<Record<string, string>>({});
  const [roles, setRoles] = useState<Record<string, string>>({});
  const [security, setSecurity] = useState<SecurityStatus | null>(null);
  const [saving, setSaving] = useState(false);
  const [totpOn, setTotpOn] = useState(false);
  const [apiKeys, setApiKeys] = useState<ApiKeyRow[]>([]);
  const [enrollOpen, setEnrollOpen] = useState(false);
  const [otpauth, setOtpauth] = useState<string | null>(null);
  const [recovery, setRecovery] = useState<string[]>([]);
  const [confirmCode, setConfirmCode] = useState("");
  const [form] = Form.useForm<PasswordForm>();

  const refreshMfa = useCallback(async () => {
    try {
      const status = await authApi.mfaStatus();
      setTotpOn(Boolean(status.totp));
    } catch {
      /* optional until DI binds */
    }
  }, []);

  const refreshKeys = useCallback(async () => {
    try {
      const body = await authApi.listApiKeys();
      setApiKeys(body.data ?? []);
    } catch {
      setApiKeys([]);
    }
  }, []);

  useEffect(() => {
    void authApi.me(true).then(async (identity) => {
      setMe(identity);
      const [deptRows, roleRows, securityBody] = await Promise.all([
        client
          .get<{ data: Array<{ id: string; name: string }> }>("/admin/depts?_limit=200")
          .then((body) => body.data ?? [])
          .catch(() => []),
        client
          .get<{ data: Array<{ id: string; name: string }> }>("/admin/roles?_limit=200")
          .then((body) => body.data ?? [])
          .catch(() => []),
        client
          .get<{ data: SecurityStatus }>("/admin/security/status")
          .then((body) => body.data ?? null)
          .catch(() => null),
      ]);
      setDepts(Object.fromEntries(deptRows.map((row) => [row.id, row.name])));
      setRoles(Object.fromEntries(roleRows.map((row) => [row.id, row.name])));
      setSecurity(securityBody);
      if (securityBody?.totp_mfa?.admin_ux === "wired") void refreshMfa();
      if (securityBody?.api_keys?.admin_ux === "wired") void refreshKeys();
    });
  }, [refreshKeys, refreshMfa]);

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
      const issued = await authApi.issueApiKey([]);
      modal.success({
        title: t("profile.apiKeyIssued"),
        content: (
          <Typography.Paragraph copyable>{issued.plaintext}</Typography.Paragraph>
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
  const totpWired = security?.totp_mfa?.admin_ux === "wired";
  const keysWired = security?.api_keys?.admin_ux === "wired";

  return (
    <PageContainer header={{ title: t("profile.title") }}>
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
              <Descriptions.Item label="ID">{me?.id ?? "-"}</Descriptions.Item>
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
            <Form<PasswordForm> form={form} layout="vertical" style={{ maxWidth: 420 }}>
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

            {keysWired ? (
              <div style={{ marginTop: 28 }}>
                <Space style={{ width: "100%", justifyContent: "space-between" }}>
                  <Typography.Title level={5} style={{ margin: 0 }}>
                    {t("profile.apiKeys")}
                  </Typography.Title>
                  <Button onClick={() => void issueKey()}>{t("profile.apiKeyIssue")}</Button>
                </Space>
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
                      render: (scopes: string[]) => scopes?.join(", ") || "*",
                    },
                    {
                      title: t("common.operations"),
                      key: "actions",
                      render: (_, row) => (
                        <Button
                          type="link"
                          danger
                          onClick={() => {
                            void authApi
                              .revokeApiKey(row.id)
                              .then(() => {
                                message.success(t("profile.apiKeyRevoked"));
                                void refreshKeys();
                              })
                              .catch((error: Error) => message.error(error.message));
                          }}
                        >
                          {t("profile.apiKeyRevoke")}
                        </Button>
                      ),
                    },
                  ]}
                />
              </div>
            ) : null}

            {security ? (
              <div style={{ marginTop: 28 }}>
                <Typography.Title level={5} style={{ marginTop: 0 }}>
                  {t("profile.enterpriseAuth")}
                </Typography.Title>
                <Typography.Paragraph type="secondary">
                  {t("profile.enterpriseAuthHint")}
                </Typography.Paragraph>
                <Space direction="vertical" size={10} style={{ width: "100%" }}>
                  {(
                    [
                      ["totp_mfa", t("profile.totp")],
                      ["webauthn", t("profile.webauthn")],
                      ["api_keys", t("profile.apiKeys")],
                      ["oidc", "OIDC"],
                      ["saml", "SAML"],
                    ] as const
                  ).map(([key, label]) => {
                    const surface = security[key];
                    if (!surface) return null;
                    return (
                      <Space key={key} wrap size={[8, 8]}>
                        <Typography.Text>{label}</Typography.Text>
                        <Tag color={gradeColor(surface.grade)}>
                          {surface.grade ?? "—"}
                        </Tag>
                        <Tag>
                          {surface.admin_ux === "wired"
                            ? t("profile.uxWired")
                            : surface.admin_ux === "status_only"
                              ? t("profile.uxStatusOnly")
                              : (surface.admin_ux ?? "—")}
                        </Tag>
                        {surface.notes ? (
                          <Typography.Text type="secondary" style={{ fontSize: 12 }}>
                            {surface.notes}
                          </Typography.Text>
                        ) : null}
                      </Space>
                    );
                  })}
                </Space>
              </div>
            ) : null}
          </Card>
        </Col>
      </Row>

      <Modal
        open={enrollOpen}
        title={t("profile.totpEnroll")}
        okText={t("profile.totpConfirm")}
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
    </PageContainer>
  );
}
