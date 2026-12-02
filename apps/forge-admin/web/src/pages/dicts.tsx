import { dictItemsResource, dictTypesResource } from "@forge/admin-core";
import { Tabs } from "antd";
import { useTranslation } from "react-i18next";
import { CrudPage } from "./crud-page";

export function DictsPage() {
  const { t } = useTranslation();
  return (
    <Tabs
      className="fa-page-tabs"
      items={[
        {
          key: "types",
          label: t("dicts.types"),
          children: <CrudPage resource={dictTypesResource} />,
        },
        {
          key: "items",
          label: t("dicts.items"),
          children: <CrudPage resource={dictItemsResource} />,
        },
      ]}
    />
  );
}
