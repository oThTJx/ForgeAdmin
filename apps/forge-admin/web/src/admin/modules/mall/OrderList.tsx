import { App, Button, Space } from "antd";
import { useGetIdentity } from "@refinedev/core";
import { useTranslation } from "react-i18next";
import { hasPermission } from "@/admin";
import { adminApi } from "../../../forge-client";
import { CrudPage } from "../../../pages/crud-page";
import type { CrudResource } from "../../shell/resources";

const mallOrderResource: CrudResource = {
  key: "biz.mall",
  schemaId: "mall.order",
  titleKey: "mall.title",
  listPath: "/admin/mall",
  writePath: "/admin/mall",
  idField: "id",
  pageSize: 20,
  searchable: true,
  capabilities: {
    create: true,
    edit: false,
    delete: true,
    softDelete: true,
    excel: false,
    batchDelete: false,
    versionField: "version",
  },
  columns: [
    { key: "id", labelKey: "mall.id", editable: false, hideInForm: true },
    { key: "buyer_id", labelKey: "mall.buyerId", required: true },
    {
      key: "total_cents",
      labelKey: "mall.totalCents",
      required: true,
      format: "number",
    },
    {
      key: "accrual_id",
      labelKey: "mall.accrualId",
      editable: false,
      hideInForm: true,
    },
    {
      key: "status",
      labelKey: "mall.status",
      editable: false,
      hideInForm: true,
      format: "status",
    },
    {
      key: "created_at",
      labelKey: "mall.createdAt",
      editable: false,
      hideInForm: true,
      format: "datetime",
    },
    {
      key: "version",
      labelKey: "mall.version",
      editable: false,
      hideInForm: true,
      hideInTable: true,
      format: "number",
    },
    {
      key: "deleted",
      labelKey: "mall.deleted",
      editable: false,
      hideInForm: true,
      hideInTable: true,
      format: "boolean",
    },
  ],
  relations: [],
};

export function MallOrderList() {
  const { t } = useTranslation();
  const { message } = App.useApp();
  const { data: identity } = useGetIdentity<{ permissions?: string[] }>();
  const permissions = identity?.permissions ?? [];
  const allowCancel = hasPermission(permissions, "mall.order", "cancel");

  return (
    <CrudPage
      resource={mallOrderResource}
      extraActions={(row, { reload }) => {
        const status = String(row.status ?? "open");
        if (!allowCancel || status !== "open") return null;
        return (
          <Space size={0}>
            <Button
              type="link"
              danger
              onClick={() => {
                void (async () => {
                  try {
                    await adminApi.recordAction(
                      mallOrderResource,
                      String(row.id),
                      "cancel",
                      {},
                    );
                    message.success(t("mall.cancelled"));
                    reload();
                  } catch (e) {
                    message.error(e instanceof Error ? e.message : String(e));
                  }
                })();
              }}
            >
              {t("mall.cancel")}
            </Button>
          </Space>
        );
      }}
    />
  );
}
