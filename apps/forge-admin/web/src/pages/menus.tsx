import type { MenuNode } from "@/admin/menu/model";
import { Button } from "antd";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import { AdminPage } from "../components/AdminPage";
import { AdminState } from "../components/AdminState";
import { ListSurfacePending } from "../shell/list-surface";
import { MenuFormDrawer } from "./menus/MenuFormDrawer";
import { MenuTreeTable } from "./menus/MenuTreeTable";
import { useMenusList } from "./menus/use-menus-admin";

export function MenusPage() {
  const { t } = useTranslation();
  const { data = [], isLoading, isError, error, refetch, isFetching } = useMenusList();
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

  const showInitialPending = isLoading && data.length === 0;

  return (
    <AdminPage title={t("menus.title")} subtitle={t("menus.subtitle")}>
      {showInitialPending ? (
        <div className="fa-card fa-table-card">
          <ListSurfacePending />
        </div>
      ) : isError ? (
        <div className="fa-card fa-table-card">
          <AdminState
            tone="error"
            title={t("common.loadFailed")}
            description={(error as Error)?.message}
            action={
              <Button type="link" onClick={() => void refetch()}>
                {t("common.retry")}
              </Button>
            }
          />
        </div>
      ) : (
        <MenuTreeTable
          rows={data}
          refreshing={isFetching}
          onRefresh={() => void refetch()}
          onCreate={onCreate}
          onEdit={onEdit}
        />
      )}
      <MenuFormDrawer
        open={open}
        rows={data}
        editing={editing}
        parentId={parentId}
        onClose={() => setOpen(false)}
      />
    </AdminPage>
  );
}
