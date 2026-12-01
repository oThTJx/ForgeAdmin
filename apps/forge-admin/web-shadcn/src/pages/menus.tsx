import { menusResource } from "@admin-core";
import { CrudPage } from "../components/crud";

export function MenusPage() {
  return <CrudPage resource={menusResource} tree />;
}
