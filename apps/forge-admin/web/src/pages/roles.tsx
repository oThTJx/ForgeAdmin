import { rolesResource } from "@forge/admin-core";
import { CrudPage } from "./crud-page";

export function RolesPage() {
  return <CrudPage resource={rolesResource} />;
}
