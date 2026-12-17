import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  Alert,
  App,
  Button,
  Card,
  Drawer,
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
import { useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { useIdentity } from "@/core/auth/identity";
import { formatDateTime } from "@/core/platform/format";
import { DIALOG_WIDTHS } from "@/core/platform/dialogs";
import { adminQueryKeys } from "@/core/query/keys";
import { mallApi } from "@/runtime/forge-client";
import type {
  MallCategory,
  MallCategoryInput,
  MallProductInput,
  MallProductView,
  MallSku,
  MallSkuInput,
} from "@/core/http/mall-api";
import { can, centsToYuan, money, statusColor, yuanToCents, mallStatusLabel, mallStatusOptions } from "./shared";
import type { ProductFormValue } from "./shared";

type CategoryFormValue = MallCategoryInput;

export function ProductsTab() {
  const { t } = useTranslation();
  const { message } = App.useApp();
  const queryClient = useQueryClient();
  const permissions = useIdentity().data?.permissions ?? [];
  const canWrite = can(permissions, "mall.product.manage");
  const canAdjust = can(permissions, "mall.inventory.adjust");

  const [page, setPage] = useState(1);
  const [filters, setFilters] = useState({
    q: "",
    status: "",
    merchant_id: "",
    category_id: "",
  });
  const [productOpen, setProductOpen] = useState(false);
  const [productForm] = Form.useForm<ProductFormValue>();
  const skuRows = Form.useWatch("skus", productForm) ?? [];
  const [categoryOpen, setCategoryOpen] = useState(false);
  const [categoryForm] = Form.useForm<CategoryFormValue>();
  const [adjustSku, setAdjustSku] = useState<MallSku | null>(null);
  const [adjustForm] = Form.useForm<{ delta: number; reason: string }>();

  const merchantsQuery = useQuery({
    queryKey: adminQueryKeys.mall.merchants(),
    queryFn: mallApi.merchants,
  });
  const categoriesQuery = useQuery({
    queryKey: adminQueryKeys.mall.categories(),
    queryFn: mallApi.categories,
  });
  const brandsQuery = useQuery({
    queryKey: adminQueryKeys.mall.brands(),
    queryFn: mallApi.brands,
  });
  const freightQuery = useQuery({
    queryKey: adminQueryKeys.mall.freightTemplates(),
    queryFn: mallApi.freightTemplates,
  });
  const productQuery = { ...filters, page, pageSize: 20 };
  const productsQuery = useQuery({
    queryKey: adminQueryKeys.mall.products(productQuery),
    queryFn: () => mallApi.products(productQuery),
  });

  const merchants = useMemo(() => merchantsQuery.data?.data ?? [], [merchantsQuery.data]);
  const categories = useMemo(
    () => categoriesQuery.data?.data ?? [],
    [categoriesQuery.data],
  );
  const brands = useMemo(() => brandsQuery.data?.data ?? [], [brandsQuery.data]);
  const freightTemplates = useMemo(
    () => freightQuery.data?.data ?? [],
    [freightQuery.data],
  );
  const brandNames = useMemo(
    () => new Map(brands.map((row) => [row.id, row.name])),
    [brands],
  );
  const products = productsQuery.data?.data ?? [];
  const merchantNames = useMemo(
    () => new Map(merchants.map((row) => [row.id, row.name])),
    [merchants],
  );
  const merchantCurrencies = useMemo(
    () => new Map(merchants.map((row) => [row.id, row.currency])),
    [merchants],
  );
  const categoryNames = useMemo(
    () => new Map(categories.map((row) => [row.id, row.name])),
    [categories],
  );

  const invalidateProducts = () =>
    Promise.all([
      queryClient.invalidateQueries({ queryKey: adminQueryKeys.mall.all() }),
    ]);

  const saveProduct = useMutation({
    mutationFn: (body: MallProductInput) => mallApi.saveProduct(body),
    onSuccess: async () => {
      message.success(t("mall.saved"));
      setProductOpen(false);
      await invalidateProducts();
    },
    onError: (error: unknown) => message.error(String(error)),
  });
  const setStatus = useMutation({
    mutationFn: ({ id, status }: { id: string; status: string }) =>
      mallApi.setProductStatus(id, status),
    onSuccess: async () => {
      message.success(t("mall.saved"));
      await invalidateProducts();
    },
    onError: (error: unknown) => message.error(String(error)),
  });
  const saveCategory = useMutation({
    mutationFn: (body: MallCategoryInput) => mallApi.saveCategory(body),
    onSuccess: async () => {
      message.success(t("mall.saved"));
      setCategoryOpen(false);
      await invalidateProducts();
    },
    onError: (error: unknown) => message.error(String(error)),
  });
  const adjustStock = useMutation({
    mutationFn: ({
      skuId,
      delta,
      reason,
    }: {
      skuId: string;
      delta: number;
      reason: string;
    }) => mallApi.adjustStock(skuId, delta, reason),
    onSuccess: async () => {
      message.success(t("mall.stockAdjusted"));
      setAdjustSku(null);
      await invalidateProducts();
    },
    onError: (error: unknown) => message.error(String(error)),
  });

  const openCategoryCreate = () => {
    categoryForm.resetFields();
    categoryForm.setFieldsValue({ status: "active", sort: 0 });
    setCategoryOpen(true);
  };

  const openCreate = () => {
    productForm.resetFields();
    productForm.setFieldsValue({
      merchant_id: merchants[0]?.id ?? "",
      category_id: categories[0]?.id,
      title: "",
      subtitle: "",
      description: "",
      images: [],
      status: "draft",
      sort: 0,
      tax_percent: 0,
      brand_id: undefined,
      freight_template_id: freightTemplates[0]?.id,
      skus: [
        {
          code: "",
          spec: "{}",
          price_yuan: 0,
          stock: 0,
          status: "active",
        },
      ],
    });
    setProductOpen(true);
  };

  const openEdit = (row: MallProductView) => {
    productForm.setFieldsValue({
      id: row.id,
      merchant_id: row.merchant_id,
      category_id: row.category_id ?? undefined,
      brand_id: row.brand_id ?? undefined,
      freight_template_id: row.freight_template_id ?? undefined,
      title: row.title,
      subtitle: row.subtitle ?? "",
      description: row.description ?? "",
      images: row.images ?? [],
      status: row.status,
      sort: row.sort,
      tax_percent: row.tax_bps / 100,
      skus: row.skus.map((sku) => ({
        id: sku.id,
        code: sku.code,
        spec: JSON.stringify(sku.spec ?? {}),
        price_yuan: centsToYuan(sku.price_cents),
        compare_at_yuan:
          sku.compare_at_cents == null ? null : centsToYuan(sku.compare_at_cents),
        cost_yuan: sku.cost_cents == null ? null : centsToYuan(sku.cost_cents),
        stock: sku.stock,
        status: sku.status,
      })),
    });
    setProductOpen(true);
  };

  const submitProduct = async () => {
    const values = await productForm.validateFields();
    if (!values.skus?.length) {
      message.error(t("mall.skuRequired"));
      return;
    }
    const skus: MallSkuInput[] = [];
    for (const sku of values.skus) {
      let spec: unknown = {};
      try {
        spec = sku.spec?.trim() ? JSON.parse(sku.spec) : {};
      } catch {
        message.error(`${t("mall.invalidSpec")}: ${sku.code}`);
        return;
      }
      skus.push({
        id: sku.id,
        code: sku.code,
        spec,
        price_cents: yuanToCents(sku.price_yuan),
        compare_at_cents:
          sku.compare_at_yuan == null ? null : yuanToCents(sku.compare_at_yuan),
        cost_cents: sku.cost_yuan == null ? null : yuanToCents(sku.cost_yuan),
        stock: sku.stock,
        status: sku.status,
      });
    }
    saveProduct.mutate({
      id: values.id,
      merchant_id: values.merchant_id,
      category_id: values.category_id ?? null,
      brand_id: values.brand_id ?? null,
      freight_template_id: values.freight_template_id ?? null,
      title: values.title,
      subtitle: values.subtitle ?? null,
      description: values.description ?? null,
      images: values.images ?? [],
      status: values.status,
      sort: values.sort ?? 0,
      tax_bps: Math.round((values.tax_percent ?? 0) * 100),
      skus,
    });
  };

  const submitCategory = async () => {
    const values = await categoryForm.validateFields();
    saveCategory.mutate({
      id: values.id,
      name: values.name,
      parent_id: values.parent_id ?? null,
      sort: values.sort ?? 0,
      status: values.status ?? "active",
    });
  };

  const skuColumns: ColumnsType<MallSku> = [
    { title: t("mall.skuCode"), dataIndex: "code" },
    {
      title: t("mall.price"),
      dataIndex: "price_cents",
      render: (value: number, row) =>
        money(value, merchantCurrencies.get(row.merchant_id)),
    },
    {
      title: t("mall.stock"),
      dataIndex: "stock",
      render: (value: number, row) => (
        <span>
          {value} <Tag>{`${t("mall.reserved")} ${row.reserved}`}</Tag>
        </span>
      ),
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
        canAdjust ? (
          <Button
            type="link"
            onClick={() => {
              setAdjustSku(row);
              adjustForm.setFieldsValue({ delta: 0, reason: "manual" });
            }}
          >
            {t("mall.adjustStock")}
          </Button>
        ) : null,
    },
  ];

  const columns: ColumnsType<MallProductView> = [
    { title: t("mall.productTitle"), dataIndex: "title" },
    {
      title: t("mall.merchant"),
      dataIndex: "merchant_id",
      render: (value: string) => merchantNames.get(value) ?? value,
    },
    {
      title: t("mall.category"),
      dataIndex: "category_id",
      render: (value: string | null | undefined) =>
        value ? (categoryNames.get(value) ?? value) : "-",
    },
    {
      title: t("mall.brand"),
      dataIndex: "brand_id",
      render: (value: string | null | undefined) =>
        value ? (brandNames.get(value) ?? value) : "-",
    },
    {
      title: t("mall.status"),
      dataIndex: "status",
      render: (value: string) => <Tag color={statusColor(value)}>{mallStatusLabel(t, value)}</Tag>,
    },
    { title: t("mall.sales"), dataIndex: "sales" },
    {
      title: t("mall.skus"),
      key: "skus",
      render: (_, row) =>
        t("mall.skuSummary", {
          count: row.skus.length,
          stock: row.skus.reduce((sum, sku) => sum + sku.stock, 0),
        }),
    },
    {
      title: t("mall.updatedAt"),
      dataIndex: "updated_at_unix_ms",
      render: (value: number) => formatDateTime(value),
    },
    {
      title: t("mall.actions"),
      key: "actions",
      render: (_, row) => (
        <Space size={0} wrap>
          {canWrite ? (
            <>
              <Button type="link" onClick={() => openEdit(row)}>
                {t("mall.edit")}
              </Button>
              {row.status === "on_sale" ? (
                <Button
                  type="link"
                  onClick={() =>
                    setStatus.mutate({ id: row.id, status: "off_sale" })
                  }
                >
                  {t("mall.unpublish")}
                </Button>
              ) : (
                <Button
                  type="link"
                  onClick={() => setStatus.mutate({ id: row.id, status: "on_sale" })}
                >
                  {t("mall.publish")}
                </Button>
              )}
            </>
          ) : null}
        </Space>
      ),
    },
  ];

  const categoryColumns: ColumnsType<MallCategory> = [
    { title: t("mall.categoryName"), dataIndex: "name" },
    {
      title: t("mall.parentCategory"),
      dataIndex: "parent_id",
      render: (value: string | null | undefined) =>
        value ? (categoryNames.get(value) ?? value) : "-",
    },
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
              categoryForm.setFieldsValue({
                id: row.id,
                name: row.name,
                parent_id: row.parent_id ?? undefined,
                sort: row.sort,
                status: row.status,
              });
              setCategoryOpen(true);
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
        title={t("mall.products")}
        extra={
          canWrite ? (
            <Space>
              <Button onClick={openCategoryCreate}>{t("mall.newCategory")}</Button>
              <Button type="primary" onClick={openCreate}>
                {t("mall.newProduct")}
              </Button>
            </Space>
          ) : null
        }
      >
        <Space wrap style={{ marginBottom: 16 }}>
          <Input.Search
            allowClear
            placeholder={t("mall.searchProducts")}
            style={{ width: 220 }}
            onSearch={(q) => {
              setPage(1);
              setFilters((prev) => ({ ...prev, q }));
            }}
          />
          <Select
            allowClear
            placeholder={t("mall.status")}
            style={{ width: 140 }}
            options={mallStatusOptions(t, ["draft", "on_sale", "off_sale", "archived"])}
            onChange={(status) => {
              setPage(1);
              setFilters((prev) => ({ ...prev, status: status ?? "" }));
            }}
          />
          <Select
            allowClear
            placeholder={t("mall.merchant")}
            style={{ width: 180 }}
            options={merchants.map((row) => ({ value: row.id, label: row.name }))}
            onChange={(merchant_id) => {
              setPage(1);
              setFilters((prev) => ({ ...prev, merchant_id: merchant_id ?? "" }));
            }}
          />
          <Select
            allowClear
            placeholder={t("mall.category")}
            style={{ width: 180 }}
            options={categories.map((row) => ({ value: row.id, label: row.name }))}
            onChange={(category_id) => {
              setPage(1);
              setFilters((prev) => ({ ...prev, category_id: category_id ?? "" }));
            }}
          />
        </Space>
        {productsQuery.isError ? (
          <Alert
            type="error"
            showIcon
            title={String(productsQuery.error)}
            style={{ marginBottom: 16 }}
          />
        ) : null}
        <Table<MallProductView>
          rowKey="id"
          loading={productsQuery.isLoading}
          dataSource={products}
          columns={columns}
          pagination={{
            current: page,
            pageSize: 20,
            total: productsQuery.data?.total ?? 0,
            showSizeChanger: false,
            onChange: setPage,
          }}
          expandable={{
            expandedRowRender: (row) => (
              <Table<MallSku>
                rowKey="id"
                size="small"
                pagination={false}
                dataSource={row.skus}
                columns={skuColumns}
              />
            ),
          }}
        />
      </Card>

      <Card className="fa-card" title={t("mall.categories")}>
        <Table<MallCategory>
          rowKey="id"
          size="small"
          loading={categoriesQuery.isLoading}
          dataSource={categories}
          columns={categoryColumns}
          pagination={false}
        />
      </Card>

      <Drawer
        open={productOpen}
        title={productForm.getFieldValue("id") ? t("mall.editProduct") : t("mall.newProduct")}
        size={DIALOG_WIDTHS.formDrawerWide}
        onClose={() => setProductOpen(false)}
        extra={
          <Space>
            <Button onClick={() => setProductOpen(false)}>{t("common.cancel")}</Button>
            <Button
              type="primary"
              loading={saveProduct.isPending}
              onClick={() => void submitProduct()}
            >
              {t("common.save")}
            </Button>
          </Space>
        }
        forceRender
      >
        <Form<ProductFormValue> form={productForm} layout="vertical">
          <Form.Item name="id" hidden>
            <Input />
          </Form.Item>
          <div className="fa-form-grid">
            <Form.Item
              name="merchant_id"
              label={t("mall.merchant")}
              rules={[{ required: true }]}
            >
              <Select
                options={merchants.map((row) => ({ value: row.id, label: row.name }))}
              />
            </Form.Item>
            <Form.Item name="category_id" label={t("mall.category")}>
              <Select
                allowClear
                options={categories.map((row) => ({ value: row.id, label: row.name }))}
              />
            </Form.Item>
            <Form.Item name="brand_id" label={t("mall.brand")}>
              <Select
                allowClear
                options={brands.map((row) => ({ value: row.id, label: row.name }))}
              />
            </Form.Item>
            <Form.Item name="freight_template_id" label={t("mall.freightTemplate")}>
              <Select
                allowClear
                options={freightTemplates.map((row) => ({
                  value: row.id,
                  label: row.name,
                }))}
              />
            </Form.Item>
            <Form.Item name="status" label={t("mall.status")} rules={[{ required: true }]}>
              <Select
                options={mallStatusOptions(t, ["draft", "on_sale", "off_sale", "archived"])}
              />
            </Form.Item>
            <Form.Item name="sort" label={t("mall.sort")}>
              <InputNumber style={{ width: "100%" }} />
            </Form.Item>
            <Form.Item name="tax_percent" label={t("mall.taxPercent")}>
              <InputNumber min={0} max={100} precision={2} style={{ width: "100%" }} />
            </Form.Item>
          </div>
          <Form.Item name="title" label={t("mall.productTitle")} rules={[{ required: true }]}>
            <Input />
          </Form.Item>
          <Form.Item name="subtitle" label={t("mall.subtitle")}>
            <Input />
          </Form.Item>
          <Form.Item name="description" label={t("mall.description")}>
            <Input.TextArea rows={3} />
          </Form.Item>
          <Form.Item name="images" label={t("mall.images")}>
            <Select mode="tags" tokenSeparators={[",", " "]} />
          </Form.Item>

          <Form.List name="skus">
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
                        name={[field.name, "code"]}
                        label={t("mall.skuCode")}
                        rules={[{ required: true }]}
                      >
                        <Input style={{ width: 160 }} />
                      </Form.Item>
                      <Form.Item
                        name={[field.name, "price_yuan"]}
                        label={t("mall.priceYuan")}
                        rules={[{ required: true }]}
                      >
                        <InputNumber min={0} precision={2} style={{ width: 130 }} />
                      </Form.Item>
                      <Form.Item name={[field.name, "compare_at_yuan"]} label={t("mall.compareAt")}>
                        <InputNumber min={0} precision={2} style={{ width: 130 }} />
                      </Form.Item>
                      <Form.Item name={[field.name, "cost_yuan"]} label={t("mall.cost")}>
                        <InputNumber min={0} precision={2} style={{ width: 130 }} />
                      </Form.Item>
                      <Form.Item
                        name={[field.name, "stock"]}
                        label={t("mall.stock")}
                        rules={[{ required: true }]}
                        extra={
                          skuRows[field.name]?.id ? t("mall.useStockAdjust") : undefined
                        }
                      >
                        <InputNumber
                          min={0}
                          precision={0}
                          style={{ width: 110 }}
                          disabled={Boolean(skuRows[field.name]?.id)}
                        />
                      </Form.Item>
                      <Form.Item name={[field.name, "status"]} label={t("mall.status")}>
                        <Select
                          style={{ width: 110 }}
                          options={mallStatusOptions(t, ["active", "disabled"])}
                        />
                      </Form.Item>
                      <Form.Item name={[field.name, "spec"]} label={t("mall.spec")}>
                        <Input style={{ width: 200 }} placeholder='{"color":"red"}' />
                      </Form.Item>
                    </Space>
                  </Card>
                ))}
                <Button type="dashed" onClick={() => add({ status: "active", stock: 0, spec: "{}" })}>
                  {t("mall.addSku")}
                </Button>
              </Space>
            )}
          </Form.List>
        </Form>
      </Drawer>

      <Modal
        open={categoryOpen}
        title={categoryForm.getFieldValue("id") ? t("mall.editCategory") : t("mall.newCategory")}
        confirmLoading={saveCategory.isPending}
        onCancel={() => {
          setCategoryOpen(false);
          categoryForm.resetFields();
        }}
        onOk={() => void submitCategory()}
        forceRender
      >
        <Form<CategoryFormValue>
          form={categoryForm}
          layout="vertical"
          initialValues={{ status: "active", sort: 0 }}
        >
          <Form.Item name="id" hidden>
            <Input />
          </Form.Item>
          <Form.Item name="name" label={t("mall.categoryName")} rules={[{ required: true }]}>
            <Input />
          </Form.Item>
          <Form.Item name="parent_id" label={t("mall.parentCategory")}>
            <Select
              allowClear
              options={categories.map((row) => ({ value: row.id, label: row.name }))}
            />
          </Form.Item>
          <Form.Item name="sort" label={t("mall.sort")}>
            <InputNumber style={{ width: 120 }} />
          </Form.Item>
          <Form.Item name="status" label={t("mall.status")}>
            <Select
              options={mallStatusOptions(t, ["active", "disabled"])}
            />
          </Form.Item>
        </Form>
      </Modal>

      <Modal
        open={adjustSku != null}
        title={`${t("mall.adjustStock")} · ${adjustSku?.code ?? ""}`}
        confirmLoading={adjustStock.isPending}
        onCancel={() => setAdjustSku(null)}
        onOk={() =>
          void adjustForm.validateFields().then((values) =>
            adjustStock.mutate({
              skuId: adjustSku?.id ?? "",
              delta: values.delta,
              reason: values.reason,
            }),
          )
        }
        forceRender
      >
        <Form form={adjustForm} layout="vertical">
          <Form.Item
            name="delta"
            label={t("mall.stockDelta")}
            rules={[{ required: true }]}
            extra={t("mall.stockDeltaHint")}
          >
            <InputNumber precision={0} style={{ width: "100%" }} />
          </Form.Item>
          <Form.Item name="reason" label={t("mall.reason")} rules={[{ required: true }]}>
            <Input />
          </Form.Item>
        </Form>
      </Modal>
    </Space>
  );
}
