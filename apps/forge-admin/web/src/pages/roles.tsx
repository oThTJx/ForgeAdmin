import { rolesResource } from "@admin-core";
import { CrudPage } from "./crud-page";

export function RolesPage() {
  return <CrudPage resource={rolesResource} />;
}
