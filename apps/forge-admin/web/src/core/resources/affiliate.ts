import type { CrudResource } from "@/core/resources/resource-registry";

/**
 * Affiliate settlement Admin resource (feature `module-affiliate`).
 * No schema resource exists for this module, so the contract lives here
 * instead of inside the page component.
 */
export const affiliateSettlementResource: CrudResource = {
  key: "biz.affiliate",
  schemaId: "affiliate.settlement",
  titleKey: "affiliate.title",
  listPath: "/admin/affiliate",
  writePath: "/admin/affiliate",
  idField: "id",
  pageSize: 20,
  searchable: true,
  capabilities: {
    create: true,
    edit: false,
    delete: true,
    softDelete: false,
    excel: false,
    batchDelete: false,
  },
  columns: [
    { key: "id", labelKey: "affiliate.id", editable: false, hideInForm: true },
    {
      key: "order_id",
      labelKey: "affiliate.orderId",
      required: true,
      editor: {
        type: "asyncSelect",
        endpoint: "/admin/orders",
        labelField: "title",
        valueField: "id",
      },
    },
    {
      key: "total_cents",
      labelKey: "affiliate.totalCents",
      required: true,
      format: "number",
    },
    {
      key: "commission_bps",
      labelKey: "affiliate.commissionBps",
      required: true,
      format: "number",
    },
    { key: "rule_code", labelKey: "affiliate.ruleCode", required: true },
    {
      key: "created_at",
      labelKey: "affiliate.createdAt",
      editable: false,
      hideInForm: true,
      format: "datetime",
    },
  ],
  relations: [],
  initialValues: {
    commission_bps: 1200,
    rule_code: "cps",
  },
  toBody: (values) => ({
    order_id: values.order_id,
    total_cents: Number(values.total_cents ?? 0),
    commission_bps: Number(values.commission_bps ?? 1200),
    rule_code: values.rule_code || "cps",
  }),
};
