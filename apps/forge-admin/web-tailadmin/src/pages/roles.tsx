import { rolesResource } from "@admin-core";
import { CrudPage } from "../components/crud";

export function RolesPage() {
  return <CrudPage resource={rolesResource} />;
}
