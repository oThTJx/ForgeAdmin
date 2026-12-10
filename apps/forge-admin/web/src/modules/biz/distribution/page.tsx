import { CrudModalPage } from "@/pages/crud-page";
import type { CrudResource } from "@/core/resources/resource-registry";

/**
 * Distribution accruals Admin page (feature `module-distribution`).
 * Resource `distribution.plan` maps to table `distribution_accrual`.
 */
const distributionPlanResource: CrudResource = {
  key: "biz.distribution",
  schemaId: "distribution.plan",
  titleKey: "distribution.title",
  listPath: "/admin/distribution",
  writePath: "/admin/distribution",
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
    { key: "id", labelKey: "distribution.id", editable: false, hideInForm: true },
    {
      key: "idempotency_key",
      labelKey: "distribution.idempotencyKey",
      required: true,
      onlyCreate: true,
      hideInTable: true,
    },
    { key: "order_id", labelKey: "distribution.orderId", required: true },
    {
      key: "total_cents",
      labelKey: "distribution.totalCents",
      required: true,
      format: "number",
    },
    {
      key: "commission_bps",
      labelKey: "distribution.commissionBps",
      format: "number",
    },
    { key: "buyer_id", labelKey: "distribution.buyerId" },
    {
      key: "created_at",
      labelKey: "distribution.createdAt",
      editable: false,
      hideInForm: true,
      format: "datetime",
    },
  ],
  relations: [],
  initialValues: {
    commission_bps: 1000,
  },
  toBody: (values) => {
    const body: Record<string, unknown> = {
      order_id: values.order_id,
      total_cents: Number(values.total_cents ?? 0),
      commission_bps: Number(values.commission_bps ?? 1000),
      buyer_id: values.buyer_id || null,
      idempotency_key:
        values.idempotency_key ||
        `manual:${values.order_id || "x"}:${Date.now()}`,
    };
    return body;
  },
};

export default function DistributionPlanList() {
  return <CrudModalPage resource={distributionPlanResource} />;
}
