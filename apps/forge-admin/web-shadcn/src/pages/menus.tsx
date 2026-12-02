import { menusResource } from "@forge/admin-core";
import { CrudPage } from "../components/crud";

export function MenusPage() {
  return <CrudPage resource={menusResource} tree />;
}
