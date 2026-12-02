import { usersResource } from "@forge/admin-core";
import { CrudPage } from "./crud-page";

export function UsersPage() {
  return <CrudPage resource={usersResource} />;
}
