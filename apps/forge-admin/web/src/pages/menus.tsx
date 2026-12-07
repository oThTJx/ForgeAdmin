import { menusResource } from "@/admin";
import { CrudModalPage } from "./crud-page";

export function MenusPage() {
  return <CrudModalPage resource={menusResource} tree parentField="parent_id" />;
}
