import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  App,
  Button,
  Card,
  DatePicker,
  Drawer,
  Form,
  Input,
  InputNumber,
  Select,
  Space,
  Table,
  Tag,
} from "antd";
import type { ColumnsType } from "antd/es/table";
import dayjs from "dayjs";
import type { Dayjs } from "dayjs";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import { useIdentity } from "@/core/auth/identity";
import { formatDateTime } from "@/core/platform/format";
import { DIALOG_WIDTHS } from "@/core/platform/dialogs";
import { adminQueryKeys } from "@/core/query/keys";
import { mallApi } from "@/runtime/forge-client";
import type {
  MallFlashSale,
  MallFlashSaleInput,
} from "@/core/http/mall-api";
import { can, money, statusColor, yuanToCents, mallStatusLabel, mallStatusOptions } from "./shared";

type FlashItemForm = {
  id?: string;
  sku_id: string;
  price_yuan: number;
  quota: number;
  limit_per_member: number;
};

type FlashFormValue = {
  id?: string;
  name: string;
  window: [Dayjs, Dayjs];
  status: string;
  items: FlashItemForm[];
};

export function FlashSalesCard() {
  const { t } = useTranslation();
  const { message } = App.useApp();
  const queryClient = useQueryClient();
  const permissions = useIdentity().data?.permissions ?? [];
  const canWrite = can(permissions, "mall.promotion.manage");
  const [open, setOpen] = useState(false);
  const [form] = Form.useForm<FlashFormValue>();

  const salesQuery = useQuery({
    queryKey: adminQueryKeys.mall.flashSales(),
    queryFn: mallApi.flashSales,
  });
  const productsQuery = useQuery({
    queryKey: adminQueryKeys.mall.products({ flashOptions: true }),
    queryFn: () => mallApi.products({ pageSize: 200 }),
  });
  const sales = salesQuery.data?.data ?? [];
  const skuOptions = (productsQuery.data?.data ?? []).flatMap((product) =>
    product.skus.map((sku) => ({
      value: sku.id,
      label: `${product.title} · ${sku.code}`,
    })),
  );

  const save = useMutation({
    mutationFn: (body: MallFlashSaleInput) => mallApi.saveFlashSale(body),
    onSuccess: async () => {
      message.success(t("mall.saved"));
      setOpen(false);
      await queryClient.invalidateQueries({ queryKey: adminQueryKeys.mall.all() });
    },
    onError: (error: unknown) => message.error(String(error)),
  });

  const columns: ColumnsType<MallFlashSale> = [
    { title: t("mall.promotionName"), dataIndex: "name" },
    {
      title: t("mall.couponWindow"),
      key: "window",
      render: (_, row) =>
        `${formatDateTime(row.starts_at_unix_ms)} → ${formatDateTime(row.ends_at_unix_ms)}`,
    },
    {
      title: t("mall.flashItems"),
      key: "items",
      render: (_, row) =>
        row.items
          .map(
            (item) =>
              `${item.sku_id} ${money(item.price_cents)} (${item.sold}/${item.quota})`,
          )
          .join(", "),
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
                window: [dayjs(row.starts_at_unix_ms), dayjs(row.ends_at_unix_ms)],
                status: row.status,
                items: row.items.map((item) => ({
                  id: item.id,
                  sku_id: item.sku_id,
                  price_yuan: item.price_cents / 100,
                  quota: item.quota,
                  limit_per_member: item.limit_per_member,
                })),
              });
              setOpen(true);
            }}
          >
            {t("mall.edit")}
          </Button>
        ) : null,
    },
  ];

  return (
    <Card className="fa-card"
      title={t("mall.flashSales")}
      style={{ marginTop: 24 }}
      extra={
        canWrite ? (
          <Button
            type="primary"
            onClick={() => {
              form.resetFields();
              form.setFieldsValue({
                status: "active",
                window: [dayjs(), dayjs().add(1, "day")],
                items: [
                  { sku_id: "", price_yuan: 0, quota: 10, limit_per_member: 1 },
                ],
              });
              setOpen(true);
            }}
          >
            {t("mall.newFlashSale")}
          </Button>
        ) : null
      }
    >
      <Table<MallFlashSale>
        rowKey="id"
        loading={salesQuery.isLoading}
        dataSource={sales}
        columns={columns}
        pagination={{ pageSize: 20, showSizeChanger: false }}
      />

      <Drawer
        open={open}
        title={form.getFieldValue("id") ? t("mall.editFlashSale") : t("mall.newFlashSale")}
        size={DIALOG_WIDTHS.formDrawerWide}
        onClose={() => setOpen(false)}
        extra={
          <Space>
            <Button onClick={() => setOpen(false)}>{t("common.cancel")}</Button>
            <Button
              type="primary"
              loading={save.isPending}
              onClick={() =>
                void form.validateFields().then((values) =>
                  save.mutate({
                    id: values.id,
                    name: values.name,
                    starts_at_unix_ms: values.window[0].valueOf(),
                    ends_at_unix_ms: values.window[1].valueOf(),
                    status: values.status,
                    items: values.items.map((item) => ({
                      id: item.id,
                      sku_id: item.sku_id,
                      price_cents: yuanToCents(item.price_yuan),
                      quota: item.quota,
                      limit_per_member: item.limit_per_member,
                    })),
                  }),
                )
              }
            >
              {t("common.save")}
            </Button>
          </Space>
        }
        forceRender
      >
        <Form form={form} layout="vertical">
          <Form.Item name="id" hidden>
            <Input />
          </Form.Item>
          <Form.Item
            name="name"
            label={t("mall.promotionName")}
            rules={[{ required: true }]}
          >
            <Input />
          </Form.Item>
          <Form.Item name="window" label={t("mall.couponWindow")} rules={[{ required: true }]}>
            <DatePicker.RangePicker showTime style={{ width: "100%" }} />
          </Form.Item>
          <Form.Item name="status" label={t("mall.status")}>
            <Select
              options={mallStatusOptions(t, ["active", "disabled"])}
            />
          </Form.Item>
          <Form.List name="items">
            {(fields, { add, remove }) => (
              <Space orientation="vertical" style={{ width: "100%" }}>
                {fields.map((field) => (
                  <Card
                    key={field.key}
                    size="small"
                    extra={
                      fields.length > 1 ? (
                        <Button danger type="link" onClick={() => remove(field.name)}>
                          {t("mall.removeSku")}
                        </Button>
                      ) : null
                    }
                  >
                    <Form.Item name={[field.name, "id"]} hidden>
                      <Input />
                    </Form.Item>
                    <Space wrap>
                      <Form.Item
                        name={[field.name, "sku_id"]}
                        label={t("mall.skuCode")}
                        rules={[{ required: true }]}
                      >
                        <Select showSearch style={{ width: 260 }} options={skuOptions} />
                      </Form.Item>
                      <Form.Item
                        name={[field.name, "price_yuan"]}
                        label={t("mall.priceYuan")}
                        rules={[{ required: true }]}
                      >
                        <InputNumber min={0} precision={2} style={{ width: 130 }} />
                      </Form.Item>
                      <Form.Item name={[field.name, "quota"]} label={t("mall.quota")}>
                        <InputNumber min={0} precision={0} style={{ width: 110 }} />
                      </Form.Item>
                      <Form.Item
                        name={[field.name, "limit_per_member"]}
                        label={t("mall.perMemberLimit")}
                      >
                        <InputNumber min={1} precision={0} style={{ width: 130 }} />
                      </Form.Item>
                    </Space>
                  </Card>
                ))}
                <Button
                  type="dashed"
                  onClick={() =>
                    add({ sku_id: "", price_yuan: 0, quota: 10, limit_per_member: 1 })
                  }
                >
                  {t("mall.addSku")}
                </Button>
              </Space>
            )}
          </Form.List>
        </Form>
      </Drawer>
    </Card>
  );
}
