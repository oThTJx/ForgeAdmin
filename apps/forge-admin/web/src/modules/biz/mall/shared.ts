import { statusLabel, statusOptions, type Translate } from "@/core/platform/status";

export function can(
  permissions: readonly string[] | null | undefined,
  code: string,
): boolean {
  if (!permissions) return false;
  return permissions.includes("*") || permissions.includes(code);
}

export function money(
  cents: number | null | undefined,
  currency = "CNY",
): string {
  return `${currency} ${((cents ?? 0) / 100).toFixed(2)}`;
}

export function yuanToCents(value: number | null | undefined): number {
  return Math.round((value ?? 0) * 100);
}

export function centsToYuan(value: number | null | undefined): number {
  return (value ?? 0) / 100;
}

export const statusColor = (status: string): string | undefined => {
  switch (status) {
    case "active":
    case "on_sale":
    case "paid":
    case "shipped":
    case "completed":
    case "approved":
    case "settled":
      return "green";
    case "draft":
    case "pending":
    case "pending_payment":
    case "unpaid":
    case "unfulfilled":
      return "gold";
    case "suspended":
    case "off_sale":
    case "disabled":
    case "rejected":
    case "partially_refunded":
      return "orange";
    case "closed":
    case "archived":
    case "cancelled":
    case "refunded":
    case "failed":
      return "red";
    default:
      return undefined;
  }
};

export const mallStatusLabel = (t: Translate, value: string) =>
  statusLabel(t, "mall", value);

export const mallStatusOptions = (t: Translate, values: readonly string[]) =>
  statusOptions(t, "mall", values);

export type SkuFormValue = {
  id?: string;
  code: string;
  spec?: string;
  price_yuan: number;
  compare_at_yuan?: number | null;
  cost_yuan?: number | null;
  stock: number;
  status: string;
};

export type ProductFormValue = {
  id?: string;
  merchant_id: string;
  category_id?: string;
  brand_id?: string;
  freight_template_id?: string;
  title: string;
  subtitle?: string;
  description?: string;
  images?: string[];
  status: string;
  sort: number;
  tax_percent: number;
  skus: SkuFormValue[];
};
