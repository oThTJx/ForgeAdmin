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
import { adminQueryKeys } from "@/core/query/keys";
import { mallApi } from "@/runtime/forge-client";
import type {
  MallBrand,
  MallBrandInput,
  MallFreightTemplate,
  MallFreightTemplateInput,
} from "@/core/http/mall-api";
import { can, money, statusColor, yuanToCents, mallStatusLabel, mallStatusOptions } from "./shared";

type BrandFormValue = {
  id?: string;
  name: string;
  logo_url?: string;
  sort: number;
  status: string;
};

type FreightFormValue = {
  id?: string;
  name: string;
  base_yuan: number;
  free_over_yuan: number;
  status: string;
};

export function CatalogTab() {
  const { t } = useTranslation();
  const { message } = App.useApp();
  const queryClient = useQueryClient();
  const permissions = useIdentity().data?.permissions ?? [];
  const canWrite = can(permissions, "mall.product.manage");
  const [brandOpen, setBrandOpen] = useState(false);
  const [brandForm] = Form.useForm<BrandFormValue>();
  const [freightOpen, setFreightOpen] = useState(false);
  const [freightForm] = Form.useForm<FreightFormValue>();

  const brandsQuery = useQuery({
    queryKey: adminQueryKeys.mall.brands(),
    queryFn: mallApi.brands,
  });
  const freightQuery = useQuery({
    queryKey: adminQueryKeys.mall.freightTemplates(),
    queryFn: mallApi.freightTemplates,
  });
  const brands = brandsQuery.data?.data ?? [];
  const freight = freightQuery.data?.data ?? [];

  const invalidate = () =>
    queryClient.invalidateQueries({ queryKey: adminQueryKeys.mall.all() });
  const saveBrand = useMutation({
    mutationFn: (body: MallBrandInput) => mallApi.saveBrand(body),
    onSuccess: async () => {
      message.success(t("mall.saved"));
      setBrandOpen(false);
      await invalidate();
    },
    onError: (error: unknown) => message.error(String(error)),
  });
  const saveFreight = useMutation({
    mutationFn: (body: MallFreightTemplateInput) => mallApi.saveFreightTemplate(body),
    onSuccess: async () => {
      message.success(t("mall.saved"));
      setFreightOpen(false);
      await invalidate();
    },
    onError: (error: unknown) => message.error(String(error)),
  });

  const brandColumns: ColumnsType<MallBrand> = [
    { title: t("mall.brandName"), dataIndex: "name" },
    { title: t("mall.logo"), dataIndex: "logo_url", render: (v) => v || "-" },
    { title: t("mall.sort"), dataIndex: "sort" },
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
              brandForm.setFieldsValue({
                id: row.id,
                name: row.name,
                logo_url: row.logo_url ?? "",
                sort: row.sort,
                status: row.status,
              });
              setBrandOpen(true);
            }}
          >
            {t("mall.edit")}
          </Button>
        ) : null,
    },
  ];

  const freightColumns: ColumnsType<MallFreightTemplate> = [
    { title: t("mall.freightName"), dataIndex: "name" },
    {
      title: t("mall.freightBase"),
      dataIndex: "base_cents",
      render: (value: number) => money(value),
    },
    {
      title: t("mall.freightFreeOver"),
      dataIndex: "free_over_cents",
      render: (value: number) => (value > 0 ? money(value) : t("mall.none")),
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
              freightForm.setFieldsValue({
                id: row.id,
                name: row.name,
                base_yuan: row.base_cents / 100,
                free_over_yuan: row.free_over_cents / 100,
                status: row.status,
              });
              setFreightOpen(true);
            }}
          >
            {t("mall.edit")}
          </Button>
        ) : null,
    },
  ];

  return (
    <Space orientation="vertical" size="large" style={{ width: "100%" }}>
      <Card className="fa-card"
        title={t("mall.brands")}
        extra={
          canWrite ? (
            <Button
              type="primary"
              onClick={() => {
                brandForm.resetFields();
                brandForm.setFieldsValue({ sort: 0, status: "active" });
                setBrandOpen(true);
              }}
            >
              {t("mall.newBrand")}
            </Button>
          ) : null
        }
      >
        <Table<MallBrand>
          rowKey="id"
          loading={brandsQuery.isLoading}
          dataSource={brands}
          columns={brandColumns}
          pagination={{ pageSize: 20, showSizeChanger: false }}
        />
      </Card>

      <Card className="fa-card"
        title={t("mall.freightTemplates")}
        extra={
          canWrite ? (
            <Button
              type="primary"
              onClick={() => {
                freightForm.resetFields();
                freightForm.setFieldsValue({
                  base_yuan: 0,
                  free_over_yuan: 0,
                  status: "active",
                });
                setFreightOpen(true);
              }}
            >
              {t("mall.newFreight")}
            </Button>
          ) : null
        }
      >
        <Table<MallFreightTemplate>
          rowKey="id"
          loading={freightQuery.isLoading}
          dataSource={freight}
          columns={freightColumns}
          pagination={{ pageSize: 20, showSizeChanger: false }}
        />
      </Card>

      <Modal
        open={brandOpen}
        title={brandForm.getFieldValue("id") ? t("mall.editBrand") : t("mall.newBrand")}
        confirmLoading={saveBrand.isPending}
        onCancel={() => setBrandOpen(false)}
        onOk={() =>
          void brandForm.validateFields().then((values) =>
            saveBrand.mutate({
              id: values.id,
              name: values.name,
              logo_url: values.logo_url || null,
              sort: values.sort ?? 0,
              status: values.status,
            }),
          )
        }
        forceRender
      >
        <Form form={brandForm} layout="vertical">
          <Form.Item name="id" hidden>
            <Input />
          </Form.Item>
          <Form.Item name="name" label={t("mall.brandName")} rules={[{ required: true }]}>
            <Input />
          </Form.Item>
          <Form.Item name="logo_url" label={t("mall.logo")}>
            <Input />
          </Form.Item>
          <Form.Item name="sort" label={t("mall.sort")}>
            <InputNumber style={{ width: "100%" }} />
          </Form.Item>
          <Form.Item name="status" label={t("mall.status")}>
            <Select
              options={mallStatusOptions(t, ["active", "disabled"])}
            />
          </Form.Item>
        </Form>
      </Modal>

      <Modal
        open={freightOpen}
        title={
          freightForm.getFieldValue("id") ? t("mall.editFreight") : t("mall.newFreight")
        }
        confirmLoading={saveFreight.isPending}
        onCancel={() => setFreightOpen(false)}
        onOk={() =>
          void freightForm.validateFields().then((values) =>
            saveFreight.mutate({
              id: values.id,
              name: values.name,
              base_cents: yuanToCents(values.base_yuan),
              free_over_cents: yuanToCents(values.free_over_yuan),
              status: values.status,
            }),
          )
        }
        forceRender
      >
        <Form form={freightForm} layout="vertical">
          <Form.Item name="id" hidden>
            <Input />
          </Form.Item>
          <Form.Item
            name="name"
            label={t("mall.freightName")}
            rules={[{ required: true }]}
          >
            <Input />
          </Form.Item>
          <Form.Item name="base_yuan" label={t("mall.freightBase")}>
            <InputNumber min={0} precision={2} style={{ width: "100%" }} />
          </Form.Item>
          <Form.Item name="free_over_yuan" label={t("mall.freightFreeOver")}>
            <InputNumber min={0} precision={2} style={{ width: "100%" }} />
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
