import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  App,
  Button,
  Card,
  Form,
  Input,
  InputNumber,
  Modal,
  Select,
  Space,
  Table,
  Tag,
} from "antd";
import type { ColumnsType } from "antd/es/table";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import { useIdentity } from "@/core/auth/identity";
import { formatDateTime } from "@/core/platform/format";
import { adminQueryKeys } from "@/core/query/keys";
import { mallApi } from "@/runtime/forge-client";
import type {
  MallMemberAccountView,
  MallMemberLevel,
  MallMemberLevelInput,
} from "@/core/http/mall-api";
import { can, statusColor, mallStatusLabel, mallStatusOptions } from "./shared";

type LevelFormValue = {
  id?: string;
  name: string;
  min_growth: number;
  discount_percent: number;
  status: string;
};

export function ClubTab() {
  const { t } = useTranslation();
  const { message } = App.useApp();
  const queryClient = useQueryClient();
  const permissions = useIdentity().data?.permissions ?? [];
  const canWrite = can(permissions, "mall.member.manage");
  const [open, setOpen] = useState(false);
  const [form] = Form.useForm<LevelFormValue>();

  const levelsQuery = useQuery({
    queryKey: adminQueryKeys.mall.memberLevels(),
    queryFn: mallApi.memberLevels,
  });
  const accountsQuery = useQuery({
    queryKey: adminQueryKeys.mall.memberAccounts(),
    queryFn: mallApi.memberAccounts,
  });
  const levels = levelsQuery.data?.data ?? [];
  const accounts = accountsQuery.data?.data ?? [];

  const save = useMutation({
    mutationFn: (body: MallMemberLevelInput) => mallApi.saveMemberLevel(body),
    onSuccess: async () => {
      message.success(t("mall.saved"));
      setOpen(false);
      await queryClient.invalidateQueries({ queryKey: adminQueryKeys.mall.all() });
    },
    onError: (error: unknown) => message.error(String(error)),
  });

  const levelColumns: ColumnsType<MallMemberLevel> = [
    { title: t("mall.levelName"), dataIndex: "name" },
    { title: t("mall.minGrowth"), dataIndex: "min_growth" },
    {
      title: t("mall.levelDiscount"),
      dataIndex: "discount_bps",
      render: (value: number) => `${value / 100}%`,
    },
    {
      title: t("mall.status"),
      dataIndex: "status",
      render: (value: string) => <Tag color={statusColor(value)}>{mallStatusLabel(t, value)}</Tag>,
    },
    {
      title: t("mall.actions"),
      key: "actions",
      render: (_, row) =>
        canWrite ? (
          <Button
            type="link"
            onClick={() => {
              form.setFieldsValue({
                id: row.id,
                name: row.name,
                min_growth: row.min_growth,
                discount_percent: row.discount_bps / 100,
                status: row.status,
              });
              setOpen(true);
            }}
          >
            {t("mall.edit")}
          </Button>
        ) : null,
    },
  ];

  const accountColumns: ColumnsType<MallMemberAccountView> = [
    { title: t("mall.member"), dataIndex: ["account", "member_id"] },
    { title: t("mall.tenant"), dataIndex: ["account", "tenant_id"] },
    {
      title: t("mall.level"),
      key: "level",
      render: (_, row) => row.level?.name ?? "-",
    },
    { title: t("mall.growth"), dataIndex: ["account", "growth"] },
    { title: t("mall.points"), dataIndex: ["account", "points"] },
    {
      title: t("mall.updatedAt"),
      dataIndex: ["account", "updated_at_unix_ms"],
      render: (value: number) => formatDateTime(value),
    },
  ];

  return (
    <Space orientation="vertical" size="large" style={{ width: "100%" }}>
      <Card className="fa-card"
        title={t("mall.memberLevels")}
        extra={
          canWrite ? (
            <Button
              type="primary"
              onClick={() => {
                form.resetFields();
                form.setFieldsValue({
                  min_growth: 0,
                  discount_percent: 0,
                  status: "active",
                });
                setOpen(true);
              }}
            >
              {t("mall.newLevel")}
            </Button>
          ) : null
        }
      >
        <Table<MallMemberLevel>
          rowKey="id"
          loading={levelsQuery.isLoading}
          dataSource={levels}
          columns={levelColumns}
          pagination={false}
        />
      </Card>

      <Card className="fa-card" title={t("mall.memberAccounts")}>
        <Table<MallMemberAccountView>
          rowKey={(row) => `${row.account.tenant_id}:${row.account.member_id}`}
          loading={accountsQuery.isLoading}
          dataSource={accounts}
          columns={accountColumns}
          pagination={{ pageSize: 20, showSizeChanger: false }}
        />
      </Card>

      <Modal
        open={open}
        title={form.getFieldValue("id") ? t("mall.editLevel") : t("mall.newLevel")}
        confirmLoading={save.isPending}
        onCancel={() => setOpen(false)}
        onOk={() =>
          void form.validateFields().then((values) =>
            save.mutate({
              id: values.id,
              name: values.name,
              min_growth: values.min_growth ?? 0,
              discount_bps: Math.round((values.discount_percent ?? 0) * 100),
              status: values.status,
            }),
          )
        }
        forceRender
      >
        <Form form={form} layout="vertical">
          <Form.Item name="id" hidden>
            <Input />
          </Form.Item>
          <Form.Item name="name" label={t("mall.levelName")} rules={[{ required: true }]}>
            <Input />
          </Form.Item>
          <Form.Item name="min_growth" label={t("mall.minGrowth")}>
            <InputNumber min={0} precision={0} style={{ width: "100%" }} />
          </Form.Item>
          <Form.Item name="discount_percent" label={t("mall.levelDiscount")}>
            <InputNumber min={0} max={100} precision={2} style={{ width: "100%" }} />
          </Form.Item>
          <Form.Item name="status" label={t("mall.status")}>
            <Select
              options={mallStatusOptions(t, ["active", "disabled"])}
            />
          </Form.Item>
        </Form>
      </Modal>
    </Space>
  );
}
