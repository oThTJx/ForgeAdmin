import type { MenuNode } from "@/admin/menu/model";
import { App, Card, Spin } from "antd";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import { MenuFormDrawer } from "./menus/MenuFormDrawer";
import { MenuTreeTable } from "./menus/MenuTreeTable";
import { useMenusList } from "./menus/use-menus-admin";

export function MenusPage() {
  const { t } = useTranslation();
  const { data = [], isLoading, isError, error } = useMenusList();
  const [open, setOpen] = useState(false);
  const [editing, setEditing] = useState<MenuNode | null>(null);
  const [parentId, setParentId] = useState<string | null | undefined>(null);

  const onCreate = (nextParent?: string | null) => {
    setEditing(null);
    setParentId(nextParent ?? null);
    setOpen(true);
  };

  const onEdit = (row: MenuNode) => {
    setEditing(row);
    setParentId(row.parent_id);
    setOpen(true);
  };

  return (
    <App>
      <Card title={t("menus.title")} className="fa-page-card">
        {isLoading ? (
          <div style={{ padding: 48, textAlign: "center" }}>
            <Spin />
          </div>
        ) : isError ? (
          <div role="alert">{(error as Error)?.message}</div>
        ) : (
          <MenuTreeTable rows={data} onCreate={onCreate} onEdit={onEdit} />
        )}
      </Card>
      <MenuFormDrawer
        open={open}
        rows={data}
        editing={editing}
        parentId={parentId}
        onClose={() => setOpen(false)}
      />
    </App>
  );
}
