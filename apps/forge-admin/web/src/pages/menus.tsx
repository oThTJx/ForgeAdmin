import { useTranslation } from "react-i18next";
import { CrudTable } from "./crud-table";

export function MenusPage() {
  const { t } = useTranslation();
  return (
    <CrudTable
      title={t("menus.title")}
      listPath="/admin/menus"
      writePath="/admin/menus"
      columns={[
        { title: "ID", dataIndex: "id", editable: false },
        {
          title: t("menus.parent"),
          dataIndex: "parent_id",
          editor: {
            type: "asyncSelect",
            endpoint: "/admin/menus",
            labelField: "title",
            valueField: "id",
          },
        },
        { title: t("menus.titleLabel"), dataIndex: "title", required: true },
        { title: t("menus.englishTitle"), dataIndex: "title_i18n_en" },
        { title: t("menus.path"), dataIndex: "path" },
        { title: t("menus.componentKey"), dataIndex: "component_key" },
        { title: t("menus.permission"), dataIndex: "permission" },
        {
          title: t("menus.type"),
          dataIndex: "menu_type",
          required: true,
          editor: {
            type: "select",
            options: [
              { label: t("menus.dir"), value: "dir" },
              { label: t("menus.menu"), value: "menu" },
              { label: t("menus.button"), value: "button" },
            ],
          },
        },
        {
          title: t("menus.sort"),
          dataIndex: "sort",
          editor: { type: "number" },
        },
        {
          title: t("menus.visible"),
          dataIndex: "visible",
          editor: { type: "switch" },
        },
      ]}
      prepareInitial={(row) => ({
        ...row,
        title_i18n_en:
          (row.title_i18n as Record<string, string> | undefined)?.["en-US"] ??
          "",
      })}
      toBody={(row) => ({
        id: row.id || "",
        parent_id: row.parent_id || null,
        title: row.title,
        title_i18n: {
          "zh-CN": String(row.title ?? ""),
          "en-US": String(row.title_i18n_en || row.title || ""),
        },
        path: row.path || null,
        component_key: row.component_key || null,
        permission: row.permission || null,
        menu_type: row.menu_type || "menu",
        sort: Number(row.sort ?? 0),
        visible: row.visible ?? true,
        plugin_id: row.plugin_id || null,
      })}
    />
  );
}
