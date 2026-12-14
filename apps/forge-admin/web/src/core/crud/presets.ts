import type { FieldEditor } from "@/core/resources/resource-registry";

/** Shared asyncSelect presets for cross-resource relation pickers. */

export const USER_SELECT_EDITOR: FieldEditor = {
  type: "asyncSelect",
  endpoint: "/admin/users",
  labelField: "username",
  valueField: "id",
  allowClear: true,
};

export const DEPT_SELECT_EDITOR: FieldEditor = {
  type: "asyncSelect",
  endpoint: "/admin/depts",
  labelField: "name",
  valueField: "id",
  allowClear: true,
};

export const ROLE_SELECT_EDITOR: FieldEditor = {
  type: "asyncSelect",
  endpoint: "/admin/roles",
  labelField: "name",
  valueField: "id",
  allowClear: true,
  multiple: true,
};

export const CUSTOMER_SELECT_EDITOR: FieldEditor = {
  type: "asyncSelect",
  endpoint: "/admin/customers",
  labelField: "name",
  valueField: "id",
  allowClear: true,
};

export const OPPORTUNITY_SELECT_EDITOR: FieldEditor = {
  type: "asyncSelect",
  endpoint: "/admin/opportunities",
  labelField: "title",
  valueField: "id",
  allowClear: true,
};

export const ORDER_SELECT_EDITOR: FieldEditor = {
  type: "asyncSelect",
  endpoint: "/admin/orders",
  labelField: "title",
  valueField: "id",
  allowClear: true,
};
