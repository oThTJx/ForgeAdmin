import { rolesResource } from "@/admin";
import { CrudPage } from "./crud-page";

export function RolesPage() {
  return <CrudPage resource={rolesResource} />;
}
