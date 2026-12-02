import { menusResource } from "@forge/admin-core";
import { CrudPage } from "./crud-page";

export function MenusPage() {
  return <CrudPage resource={menusResource} tree parentField="parent_id" />;
}
