import { App, Button, Space } from "antd";
import { useGetIdentity } from "@refinedev/core";
import { useTranslation } from "react-i18next";
import { hasPermission, ordersResource } from "@/admin";
import { adminApi } from "@/forge-client";
import { CrudPage } from "./crud-page";

export function OrderList() {
  const { t } = useTranslation();
  const { message } = App.useApp();
  const { data: identity } = useGetIdentity<{ permissions?: string[] }>();
  const permissions = identity?.permissions ?? [];
  const allowMarkPaid = hasPermission(permissions, "orders", "mark_paid");
  const allowCancel = hasPermission(permissions, "orders", "cancel");

  return (
    <CrudPage
      resource={ordersResource}
      extraActions={(row, { reload }) => {
        const status = String(row.status ?? "draft");
        const showMarkPaid = allowMarkPaid && status === "draft";
        const showCancel = allowCancel && (status === "draft" || status === "paid");
        if (!showMarkPaid && !showCancel) return null;
        return (
          <Space size={0}>
            {showMarkPaid ? (
              <Button
                type="link"
                onClick={() => {
                  void (async () => {
                    try {
                      await adminApi.recordAction(ordersResource, String(row.id), "mark_paid", {});
                      message.success(t("orders.markedPaid"));
                      reload();
                    } catch (e) {
                      message.error(e instanceof Error ? e.message : String(e));
                    }
                  })();
                }}
              >
                {t("orders.markPaid")}
              </Button>
            ) : null}
            {showCancel ? (
              <Button
                type="link"
                danger
                onClick={() => {
                  void (async () => {
                    try {
                      await adminApi.recordAction(ordersResource, String(row.id), "cancel", {});
                      message.success(t("orders.cancelled"));
                      reload();
                    } catch (e) {
                      message.error(e instanceof Error ? e.message : String(e));
                    }
                  })();
                }}
              >
                {t("orders.cancelOrder")}
              </Button>
            ) : null}
          </Space>
        );
      }}
    />
  );
}
