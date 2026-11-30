import { useTranslation } from "react-i18next";
import { CrudTable } from "./crud-table";

export function CrmCustomersPage() {
  const { t } = useTranslation();
  return (
    <CrudTable
      title={t("crm.customers")}
      listPath="/admin/customers"
      writePath="/admin/customers"
      columns={[
        { title: "ID", dataIndex: "id", editable: false },
        { title: t("crm.name"), dataIndex: "name", required: true },
        { title: t("crm.industry"), dataIndex: "industry" },
        { title: t("crm.owner"), dataIndex: "owner_id" },
        { title: t("crm.dept"), dataIndex: "dept_id" },
        { title: t("common.status"), dataIndex: "status" },
      ]}
      toBody={(row) => ({
        id: row.id,
        name: row.name,
        industry: row.industry || null,
        owner_id: row.owner_id || null,
        dept_id: row.dept_id || null,
        status: row.status || "active",
      })}
    />
  );
}

export function CrmContactsPage() {
  const { t } = useTranslation();
  return (
    <CrudTable
      title={t("crm.contacts")}
      listPath="/admin/contacts"
      writePath="/admin/contacts"
      columns={[
        { title: "ID", dataIndex: "id", editable: false },
        {
          title: t("crm.customerId"),
          dataIndex: "customer_id",
          required: true,
          editor: {
            type: "asyncSelect",
            endpoint: "/admin/customers",
            labelField: "name",
            valueField: "id",
          },
        },
        { title: t("crm.name"), dataIndex: "name", required: true },
        { title: t("crm.phone"), dataIndex: "phone" },
        { title: t("crm.email"), dataIndex: "email" },
      ]}
      toBody={(row) => ({
        id: row.id,
        customer_id: row.customer_id,
        name: row.name,
        phone: row.phone || null,
        email: row.email || null,
      })}
    />
  );
}

export function CrmOpportunitiesPage() {
  const { t } = useTranslation();
  return (
    <CrudTable
      title={t("crm.opportunities")}
      listPath="/admin/opportunities"
      writePath="/admin/opportunities"
      columns={[
        { title: "ID", dataIndex: "id", editable: false },
        {
          title: t("crm.customerId"),
          dataIndex: "customer_id",
          required: true,
          editor: {
            type: "asyncSelect",
            endpoint: "/admin/customers",
            labelField: "name",
            valueField: "id",
          },
        },
        { title: t("crm.title"), dataIndex: "title", required: true },
        {
          title: t("crm.amount"),
          dataIndex: "amount",
          editor: { type: "number" },
        },
        { title: t("crm.stage"), dataIndex: "stage" },
        { title: t("crm.owner"), dataIndex: "owner_id" },
        { title: t("crm.dept"), dataIndex: "dept_id" },
      ]}
      toBody={(row) => ({
        id: row.id,
        customer_id: row.customer_id,
        title: row.title,
        amount: Number(row.amount ?? 0),
        stage: row.stage || "qualify",
        owner_id: row.owner_id || null,
        dept_id: row.dept_id || null,
      })}
    />
  );
}

export function CrmActivitiesPage() {
  const { t } = useTranslation();
  return (
    <CrudTable
      title={t("crm.activities")}
      listPath="/admin/activities"
      writePath="/admin/activities"
      columns={[
        { title: "ID", dataIndex: "id", editable: false },
        { title: t("crm.customerId"), dataIndex: "customer_id" },
        { title: t("crm.opportunityId"), dataIndex: "opportunity_id" },
        { title: t("crm.kind"), dataIndex: "kind" },
        { title: t("crm.subject"), dataIndex: "subject", required: true },
        { title: t("crm.dueAt"), dataIndex: "due_at" },
        { title: t("crm.owner"), dataIndex: "owner_id" },
      ]}
      toBody={(row) => ({
        id: row.id,
        customer_id: row.customer_id || null,
        opportunity_id: row.opportunity_id || null,
        kind: row.kind || "call",
        subject: row.subject,
        due_at: row.due_at || null,
        owner_id: row.owner_id || null,
      })}
    />
  );
}

export function CrmProductsPage() {
  const { t } = useTranslation();
  return (
    <CrudTable
      title={t("crm.products")}
      listPath="/admin/products"
      writePath="/admin/products"
      columns={[
        { title: "ID", dataIndex: "id", editable: false },
        { title: t("crm.sku"), dataIndex: "sku", required: true },
        { title: t("crm.name"), dataIndex: "name", required: true },
        {
          title: t("crm.price"),
          dataIndex: "price",
          editor: { type: "number" },
        },
        { title: t("crm.unit"), dataIndex: "unit" },
      ]}
      toBody={(row) => ({
        id: row.id,
        sku: row.sku,
        name: row.name,
        price: Number(row.price ?? 0),
        unit: row.unit || "ea",
      })}
    />
  );
}
