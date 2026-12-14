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
  MallBargainActivity,
  MallBargainActivityInput,
  MallBargainRecordView,
  MallGroupActivity,
  MallGroupActivityInput,
  MallGroupRecordView,
  MallPointsActivity,
  MallPointsActivityInput,
} from "@/core/http/mall-api";
import { can, centsToYuan, money, statusColor, yuanToCents, mallStatusLabel, mallStatusOptions } from "./shared";

type SkuOption = { value: string; label: string };

type GroupFormValue = {
  id?: string;
  name: string;
  sku_id: string;
  group_price_yuan: number;
  required_members: number;
  limit_per_member: number;
  duration_hours: number;
  window: [Dayjs, Dayjs];
  status: string;
};

type BargainFormValue = {
  id?: string;
  name: string;
  sku_id: string;
  first_price_yuan: number;
  floor_price_yuan: number;
  min_reduce_yuan: number;
  max_reduce_yuan: number;
  help_max_count: number;
  duration_hours: number;
  window: [Dayjs, Dayjs];
  status: string;
};

type PointsFormValue = {
  id?: string;
  name: string;
  sku_id: string;
  points_cost: number;
  stock: number;
  total_stock: number;
  per_member_limit: number;
  status: string;
};

function windowValue(starts: number, ends: number): [Dayjs, Dayjs] {
  return starts || ends
    ? [dayjs(starts), dayjs(ends)]
    : [dayjs(), dayjs().add(30, "day")];
}

export function MarketingActivitiesCard() {
  const productsQuery = useQuery({
    queryKey: adminQueryKeys.mall.products({ marketingOptions: true }),
    queryFn: () => mallApi.products({ pageSize: 200 }),
  });
  const skuOptions = (productsQuery.data?.data ?? []).flatMap((product) =>
    product.skus.map((sku) => ({
      value: sku.id,
      label: `${product.title} · ${sku.code}`,
    })),
  );
  return (
    <>
      <GroupBuySection skuOptions={skuOptions} />
      <BargainSection skuOptions={skuOptions} />
      <PointsMallSection skuOptions={skuOptions} />
    </>
  );
}

function GroupBuySection({ skuOptions }: { skuOptions: SkuOption[] }) {
  const { t } = useTranslation();
  const { message } = App.useApp();
  const queryClient = useQueryClient();
  const permissions = useIdentity().data?.permissions ?? [];
  const canWrite = can(permissions, "mall.promotion.manage");
  const [open, setOpen] = useState(false);
  const [form] = Form.useForm<GroupFormValue>();

  const activitiesQuery = useQuery({
    queryKey: adminQueryKeys.mall.groupActivities(),
    queryFn: mallApi.groupActivities,
  });
  const recordsQuery = useQuery({
    queryKey: adminQueryKeys.mall.groupRecords(),
    queryFn: mallApi.groupRecords,
  });
  const activities = activitiesQuery.data?.data ?? [];
  const records = recordsQuery.data?.data ?? [];

  const save = useMutation({
    mutationFn: (body: MallGroupActivityInput) => mallApi.saveGroupActivity(body),
    onSuccess: async () => {
      message.success(t("mall.saved"));
      setOpen(false);
      await queryClient.invalidateQueries({ queryKey: adminQueryKeys.mall.all() });
    },
    onError: (error: unknown) => message.error(String(error)),
  });

  const columns: ColumnsType<MallGroupActivity> = [
    { title: t("mall.promotionName"), dataIndex: "name" },
    { title: t("mall.skuCode"), dataIndex: "sku_id" },
    {
      title: t("mall.groupPrice"),
      dataIndex: "group_price_cents",
      render: (value: number) => money(value),
    },
    { title: t("mall.requiredMembers"), dataIndex: "required_members" },
    { title: t("mall.perMemberLimit"), dataIndex: "limit_per_member" },
    { title: t("mall.durationHours"), dataIndex: "duration_hours" },
    {
      title: t("mall.couponWindow"),
      key: "window",
      render: (_, row) =>
        row.starts_at_unix_ms === 0 && row.ends_at_unix_ms === 0
          ? t("cms.always")
          : `${formatDateTime(row.starts_at_unix_ms)} → ${formatDateTime(row.ends_at_unix_ms)}`,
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
                sku_id: row.sku_id,
                group_price_yuan: centsToYuan(row.group_price_cents),
                required_members: row.required_members,
                limit_per_member: row.limit_per_member,
                duration_hours: row.duration_hours,
                window: windowValue(row.starts_at_unix_ms, row.ends_at_unix_ms),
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

  const recordColumns: ColumnsType<MallGroupRecordView> = [
    {
      title: t("mall.activityName"),
      key: "activity",
      render: (_, row) => row.activity.name || row.record.activity_id,
    },
    { title: t("mall.member"), dataIndex: ["record", "leader_member_id"] },
    {
      title: t("mall.memberCount"),
      key: "members",
      render: (_, row) => `${row.record.user_count}/${row.record.required_members}`,
    },
    {
      title: t("mall.status"),
      dataIndex: ["record", "status"],
      render: (value: string) => <Tag color={statusColor(value)}>{mallStatusLabel(t, value)}</Tag>,
    },
    {
      title: t("mall.expireAt"),
      dataIndex: ["record", "expire_at_unix_ms"],
      render: (value: number) => formatDateTime(value),
    },
  ];

  return (
    <Card className="fa-card"
      title={t("mall.groupBuy")}
      style={{ marginTop: 24 }}
      extra={
        canWrite ? (
          <Button
            type="primary"
            onClick={() => {
              form.resetFields();
              form.setFieldsValue({
                required_members: 2,
                limit_per_member: 1,
                duration_hours: 24,
                status: "active",
                window: [dayjs(), dayjs().add(30, "day")],
              });
              setOpen(true);
            }}
          >
            {t("mall.newGroupBuy")}
          </Button>
        ) : null
      }
    >
      <Table<MallGroupActivity>
        rowKey="id"
        loading={activitiesQuery.isLoading}
        dataSource={activities}
        columns={columns}
        pagination={{ pageSize: 20, showSizeChanger: false }}
      />
      <Card title={t("mall.groupRecords")} size="small" style={{ marginTop: 16 }}>
        <Table<MallGroupRecordView>
          rowKey={(row) => row.record.id}
          loading={recordsQuery.isLoading}
          dataSource={records}
          columns={recordColumns}
          pagination={{ pageSize: 10, showSizeChanger: false }}
        />
      </Card>

      <Drawer
        open={open}
        title={form.getFieldValue("id") ? t("mall.editGroupBuy") : t("mall.newGroupBuy")}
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
                    sku_id: values.sku_id,
                    group_price_cents: yuanToCents(values.group_price_yuan),
                    required_members: values.required_members,
                    limit_per_member: values.limit_per_member,
                    duration_hours: values.duration_hours,
                    starts_at_unix_ms: values.window[0].valueOf(),
                    ends_at_unix_ms: values.window[1].valueOf(),
                    status: values.status,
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
          <Form.Item name="name" label={t("mall.promotionName")} rules={[{ required: true }]}>
            <Input />
          </Form.Item>
          <Form.Item name="sku_id" label={t("mall.skuCode")} rules={[{ required: true }]}>
            <Select showSearch style={{ width: 300 }} options={skuOptions} />
          </Form.Item>
          <Space size="middle" wrap>
            <Form.Item
              name="group_price_yuan"
              label={t("mall.groupPrice")}
              rules={[{ required: true }]}
            >
              <InputNumber min={0} precision={2} style={{ width: 140 }} />
            </Form.Item>
            <Form.Item name="required_members" label={t("mall.requiredMembers")}>
              <InputNumber min={2} precision={0} style={{ width: 130 }} />
            </Form.Item>
            <Form.Item name="limit_per_member" label={t("mall.perMemberLimit")}>
              <InputNumber min={1} precision={0} style={{ width: 130 }} />
            </Form.Item>
            <Form.Item name="duration_hours" label={t("mall.durationHours")}>
              <InputNumber min={1} precision={0} style={{ width: 140 }} />
            </Form.Item>
            <Form.Item name="status" label={t("mall.status")}>
              <Select style={{ width: 130 }} options={mallStatusOptions(t, ["active", "disabled"])} />
            </Form.Item>
          </Space>
          <Form.Item name="window" label={t("mall.couponWindow")} rules={[{ required: true }]}>
            <DatePicker.RangePicker showTime style={{ width: "100%" }} />
          </Form.Item>
        </Form>
      </Drawer>
    </Card>
  );
}

function BargainSection({ skuOptions }: { skuOptions: SkuOption[] }) {
  const { t } = useTranslation();
  const { message } = App.useApp();
  const queryClient = useQueryClient();
  const permissions = useIdentity().data?.permissions ?? [];
  const canWrite = can(permissions, "mall.promotion.manage");
  const [open, setOpen] = useState(false);
  const [form] = Form.useForm<BargainFormValue>();

  const activitiesQuery = useQuery({
    queryKey: adminQueryKeys.mall.bargainActivities(),
    queryFn: mallApi.bargainActivities,
  });
  const recordsQuery = useQuery({
    queryKey: adminQueryKeys.mall.bargainRecords(),
    queryFn: mallApi.bargainRecords,
  });
  const activities = activitiesQuery.data?.data ?? [];
  const records = recordsQuery.data?.data ?? [];

  const save = useMutation({
    mutationFn: (body: MallBargainActivityInput) =>
      mallApi.saveBargainActivity(body),
    onSuccess: async () => {
      message.success(t("mall.saved"));
      setOpen(false);
      await queryClient.invalidateQueries({ queryKey: adminQueryKeys.mall.all() });
    },
    onError: (error: unknown) => message.error(String(error)),
  });

  const columns: ColumnsType<MallBargainActivity> = [
    { title: t("mall.promotionName"), dataIndex: "name" },
    { title: t("mall.skuCode"), dataIndex: "sku_id" },
    {
      title: t("mall.firstPrice"),
      dataIndex: "first_price_cents",
      render: (value: number) => money(value),
    },
    {
      title: t("mall.floorPrice"),
      dataIndex: "floor_price_cents",
      render: (value: number) => money(value),
    },
    {
      title: t("mall.minReduce"),
      key: "reduce",
      render: (_, row) =>
        `${money(row.min_reduce_cents)} ~ ${money(row.max_reduce_cents)}`,
    },
    { title: t("mall.helpMaxCount"), dataIndex: "help_max_count" },
    {
      title: t("mall.durationHours"),
      dataIndex: "duration_hours",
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
                sku_id: row.sku_id,
                first_price_yuan: centsToYuan(row.first_price_cents),
                floor_price_yuan: centsToYuan(row.floor_price_cents),
                min_reduce_yuan: centsToYuan(row.min_reduce_cents),
                max_reduce_yuan: centsToYuan(row.max_reduce_cents),
                help_max_count: row.help_max_count,
                duration_hours: row.duration_hours,
                window: windowValue(row.starts_at_unix_ms, row.ends_at_unix_ms),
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

  const recordColumns: ColumnsType<MallBargainRecordView> = [
    {
      title: t("mall.activityName"),
      key: "activity",
      render: (_, row) => row.activity.name || row.record.activity_id,
    },
    { title: t("mall.member"), dataIndex: ["record", "member_id"] },
    {
      title: t("mall.currentPrice"),
      dataIndex: ["record", "current_price_cents"],
      render: (value: number) => money(value),
    },
    { title: t("mall.helpCount"), dataIndex: ["record", "help_count"] },
    {
      title: t("mall.status"),
      dataIndex: ["record", "status"],
      render: (value: string) => <Tag color={statusColor(value)}>{mallStatusLabel(t, value)}</Tag>,
    },
    {
      title: t("mall.expireAt"),
      dataIndex: ["record", "expire_at_unix_ms"],
      render: (value: number) => formatDateTime(value),
    },
  ];

  return (
    <Card className="fa-card"
      title={t("mall.bargain")}
      style={{ marginTop: 24 }}
      extra={
        canWrite ? (
          <Button
            type="primary"
            onClick={() => {
              form.resetFields();
              form.setFieldsValue({
                help_max_count: 5,
                duration_hours: 24,
                status: "active",
                window: [dayjs(), dayjs().add(30, "day")],
              });
              setOpen(true);
            }}
          >
            {t("mall.newBargain")}
          </Button>
        ) : null
      }
    >
      <Table<MallBargainActivity>
        rowKey="id"
        loading={activitiesQuery.isLoading}
        dataSource={activities}
        columns={columns}
        pagination={{ pageSize: 20, showSizeChanger: false }}
      />
      <Card title={t("mall.bargainRecords")} size="small" style={{ marginTop: 16 }}>
        <Table<MallBargainRecordView>
          rowKey={(row) => row.record.id}
          loading={recordsQuery.isLoading}
          dataSource={records}
          columns={recordColumns}
          pagination={{ pageSize: 10, showSizeChanger: false }}
        />
      </Card>

      <Drawer
        open={open}
        title={form.getFieldValue("id") ? t("mall.editBargain") : t("mall.newBargain")}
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
                    sku_id: values.sku_id,
                    first_price_cents: yuanToCents(values.first_price_yuan),
                    floor_price_cents: yuanToCents(values.floor_price_yuan),
                    min_reduce_cents: yuanToCents(values.min_reduce_yuan),
                    max_reduce_cents: yuanToCents(values.max_reduce_yuan),
                    help_max_count: values.help_max_count,
                    duration_hours: values.duration_hours,
                    starts_at_unix_ms: values.window[0].valueOf(),
                    ends_at_unix_ms: values.window[1].valueOf(),
                    status: values.status,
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
          <Form.Item name="name" label={t("mall.promotionName")} rules={[{ required: true }]}>
            <Input />
          </Form.Item>
          <Form.Item name="sku_id" label={t("mall.skuCode")} rules={[{ required: true }]}>
            <Select showSearch style={{ width: 300 }} options={skuOptions} />
          </Form.Item>
          <Space size="middle" wrap>
            <Form.Item name="first_price_yuan" label={t("mall.firstPrice")}>
              <InputNumber min={0} precision={2} style={{ width: 140 }} />
            </Form.Item>
            <Form.Item name="floor_price_yuan" label={t("mall.floorPrice")}>
              <InputNumber min={0} precision={2} style={{ width: 140 }} />
            </Form.Item>
            <Form.Item name="min_reduce_yuan" label={t("mall.minReduce")}>
              <InputNumber min={0} precision={2} style={{ width: 150 }} />
            </Form.Item>
            <Form.Item name="max_reduce_yuan" label={t("mall.maxReduce")}>
              <InputNumber min={0} precision={2} style={{ width: 150 }} />
            </Form.Item>
          </Space>
          <Space size="middle" wrap>
            <Form.Item name="help_max_count" label={t("mall.helpMaxCount")}>
              <InputNumber min={1} precision={0} style={{ width: 140 }} />
            </Form.Item>
            <Form.Item name="duration_hours" label={t("mall.durationHours")}>
              <InputNumber min={1} precision={0} style={{ width: 140 }} />
            </Form.Item>
            <Form.Item name="status" label={t("mall.status")}>
              <Select style={{ width: 130 }} options={mallStatusOptions(t, ["active", "disabled"])} />
            </Form.Item>
          </Space>
          <Form.Item name="window" label={t("mall.couponWindow")} rules={[{ required: true }]}>
            <DatePicker.RangePicker showTime style={{ width: "100%" }} />
          </Form.Item>
        </Form>
      </Drawer>
    </Card>
  );
}

function PointsMallSection({ skuOptions }: { skuOptions: SkuOption[] }) {
  const { t } = useTranslation();
  const { message } = App.useApp();
  const queryClient = useQueryClient();
  const permissions = useIdentity().data?.permissions ?? [];
  const canWrite = can(permissions, "mall.promotion.manage");
  const [open, setOpen] = useState(false);
  const [form] = Form.useForm<PointsFormValue>();

  const activitiesQuery = useQuery({
    queryKey: adminQueryKeys.mall.pointsActivities(),
    queryFn: mallApi.pointsActivities,
  });
  const activities = activitiesQuery.data?.data ?? [];

  const save = useMutation({
    mutationFn: (body: MallPointsActivityInput) =>
      mallApi.savePointsActivity(body),
    onSuccess: async () => {
      message.success(t("mall.saved"));
      setOpen(false);
      await queryClient.invalidateQueries({ queryKey: adminQueryKeys.mall.all() });
    },
    onError: (error: unknown) => message.error(String(error)),
  });

  const columns: ColumnsType<MallPointsActivity> = [
    { title: t("mall.promotionName"), dataIndex: "name" },
    { title: t("mall.skuCode"), dataIndex: "sku_id" },
    { title: t("mall.pointsCost"), dataIndex: "points_cost" },
    {
      title: t("mall.stock"),
      key: "stock",
      render: (_, row) => `${row.stock}/${row.total_stock}`,
    },
    { title: t("mall.perMemberLimit"), dataIndex: "per_member_limit" },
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
                sku_id: row.sku_id,
                points_cost: row.points_cost,
                stock: row.stock,
                total_stock: row.total_stock,
                per_member_limit: row.per_member_limit,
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

  return (
    <Card className="fa-card"
      title={t("mall.pointsMall")}
      style={{ marginTop: 24 }}
      extra={
        canWrite ? (
          <Button
            type="primary"
            onClick={() => {
              form.resetFields();
              form.setFieldsValue({
                points_cost: 100,
                stock: 10,
                total_stock: 10,
                per_member_limit: 1,
                status: "active",
              });
              setOpen(true);
            }}
          >
            {t("mall.newPointsActivity")}
          </Button>
        ) : null
      }
    >
      <Table<MallPointsActivity>
        rowKey="id"
        loading={activitiesQuery.isLoading}
        dataSource={activities}
        columns={columns}
        pagination={{ pageSize: 20, showSizeChanger: false }}
      />

      <Drawer
        open={open}
        title={
          form.getFieldValue("id")
            ? t("mall.editPointsActivity")
            : t("mall.newPointsActivity")
        }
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
                    sku_id: values.sku_id,
                    points_cost: values.points_cost,
                    stock: values.stock,
                    total_stock: values.total_stock,
                    per_member_limit: values.per_member_limit,
                    status: values.status,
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
          <Form.Item name="name" label={t("mall.promotionName")} rules={[{ required: true }]}>
            <Input />
          </Form.Item>
          <Form.Item name="sku_id" label={t("mall.skuCode")} rules={[{ required: true }]}>
            <Select showSearch style={{ width: 300 }} options={skuOptions} />
          </Form.Item>
          <Space size="middle" wrap>
            <Form.Item name="points_cost" label={t("mall.pointsCost")}>
              <InputNumber min={1} precision={0} style={{ width: 140 }} />
            </Form.Item>
            <Form.Item name="stock" label={t("mall.stock")}>
              <InputNumber min={0} precision={0} style={{ width: 130 }} />
            </Form.Item>
            <Form.Item name="total_stock" label={t("mall.totalStock")}>
              <InputNumber min={1} precision={0} style={{ width: 140 }} />
            </Form.Item>
            <Form.Item name="per_member_limit" label={t("mall.perMemberLimit")}>
              <InputNumber min={1} precision={0} style={{ width: 130 }} />
            </Form.Item>
            <Form.Item name="status" label={t("mall.status")}>
              <Select style={{ width: 130 }} options={mallStatusOptions(t, ["active", "disabled"])} />
            </Form.Item>
          </Space>
        </Form>
      </Drawer>
    </Card>
  );
}
