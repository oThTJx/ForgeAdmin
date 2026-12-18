import { PlusOutlined } from "@ant-design/icons";
import { useIdentity } from "@/core/auth/identity";
import { client } from "@/runtime/forge-client";
import { CrudModalPage } from "@/ui/crud/page";
import { usersResource } from "@/core/resources/resource-registry";
import { App, Button, Form, Input, Modal, Select } from "antd";
import { useMemo, useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { ProductAccess } from "./ProductAccess";

function userIdOf(row: Record<string, unknown>): string {
  return String(row.id ?? "");
}

type DeploymentRole = {
  id: string;
  name: string;
  system?: boolean;
};

function InvitePlatformUserButton() {
  const { message } = App.useApp();
  const { data: identity } = useIdentity();
  const queryClient = useQueryClient();
  const [open, setOpen] = useState(false);
  const [saving, setSaving] = useState(false);
  const [form] = Form.useForm<{ email: string; username?: string; role_ids: string[] }>();
  const allowed =
    identity?.domain === "platform" &&
    ((identity?.permissions ?? []).includes("platform.users.invite") ||
      (identity?.permissions ?? []).includes("*"));
  const rolesQuery = useQuery({
    queryKey: ["admin", "roles", "deployment-invite"],
    queryFn: async () => {
      const body = await client.get<{ data: DeploymentRole[] }>(
        "/admin/roles?pagination[page]=1&pagination[pageSize]=100",
      );
      return body.data ?? [];
    },
    enabled: open && allowed,
  });
  const roleOptions = useMemo(
    () =>
      (rolesQuery.data ?? [])
        .filter((role) => !role.id.startsWith("owner"))
        .map((role) => ({ value: role.id, label: role.name })),
    [rolesQuery.data],
  );
  if (!allowed) return null;
  const submit = async () => {
    const values = await form.validateFields();
    setSaving(true);
    try {
      await client.post("/admin/users/invite", values);
      message.success("Invited");
      setOpen(false);
      form.resetFields();
      await queryClient.invalidateQueries({ queryKey: ["admin", "users"] });
    } catch (err) {
      message.error((err as Error).message);
    } finally {
      setSaving(false);
    }
  };
  return (
    <>
      <Button
        icon={<PlusOutlined />}
        onClick={() => setOpen(true)}
        data-testid="user-invite-button"
      >
        Invite platform user
      </Button>
      <Modal
        open={open}
        title="Invite platform user"
        onCancel={() => setOpen(false)}
        onOk={() => void submit()}
        confirmLoading={saving}
        forceRender
      >
        <Form form={form} layout="vertical" initialValues={{ role_ids: [] }}>
          <Form.Item
            name="email"
            label="Email"
            rules={[{ required: true, type: "email" }]}
          >
            <Input data-testid="user-invite-email" />
          </Form.Item>
          <Form.Item name="username" label="Username">
            <Input data-testid="user-invite-username" />
          </Form.Item>
          <Form.Item name="role_ids" label="Deployment roles">
            <Select
              mode="multiple"
              options={roleOptions}
              loading={rolesQuery.isLoading}
              data-testid="user-invite-roles"
            />
          </Form.Item>
        </Form>
      </Modal>
    </>
  );
}

export default function UsersPage() {
  const isProtectedUser = (row: Record<string, unknown>) =>
    Boolean(row.is_super_admin);
  return (
    <CrudModalPage
      resource={usersResource}
      isRowReadOnly={isProtectedUser}
      toolbarExtra={<InvitePlatformUserButton />}
      extraActions={(row) => <ProductAccess userId={userIdOf(row)} />}
    />
  );
}
