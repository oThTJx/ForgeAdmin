import { Tabs } from "antd";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import { AdminPage } from "@/ui/AdminPage";
import { AfterSalesTab } from "./AfterSalesTab";
import { CatalogTab } from "./CatalogTab";
import { ClubTab } from "./ClubTab";
import { MerchantsTab } from "./MerchantsTab";
import { OrdersTab } from "./OrdersTab";
import { ProductsTab } from "./ProductsTab";
import { PromotionsTab } from "./PromotionsTab";
import { ReportsTab } from "./ReportsTab";
import { RefundsTab } from "./RefundsTab";

export default function CommercePage() {
  const { t } = useTranslation();
  const [active, setActive] = useState("products");

  return (
    <AdminPage>
      <Tabs
        activeKey={active}
        onChange={setActive}
        destroyOnHidden
        items={[
          {
            key: "products",
            label: t("mall.products"),
            children: <ProductsTab />,
          },
          {
            key: "catalog",
            label: t("mall.catalogSettings"),
            children: <CatalogTab />,
          },
          {
            key: "promotions",
            label: t("mall.promotions"),
            children: <PromotionsTab />,
          },
          {
            key: "orders",
            label: t("mall.orders"),
            children: <OrdersTab />,
          },
          {
            key: "refunds",
            label: t("mall.refunds"),
            children: <RefundsTab />,
          },
          {
            key: "club",
            label: t("mall.memberClub"),
            children: <ClubTab />,
          },
          {
            key: "after-sales",
            label: t("mall.afterSales"),
            children: <AfterSalesTab />,
          },
          {
            key: "reports",
            label: t("mall.salesReport"),
            children: <ReportsTab />,
          },
          {
            key: "merchants",
            label: t("mall.merchants"),
            children: <MerchantsTab />,
          },
        ]}
      />
    </AdminPage>
  );
}
