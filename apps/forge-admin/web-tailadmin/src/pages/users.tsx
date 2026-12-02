import { usersResource } from "@forge/admin-core";
import { CrudPage } from "../components/crud";

export function UsersPage() {
  return <CrudPage resource={usersResource} />;
}
