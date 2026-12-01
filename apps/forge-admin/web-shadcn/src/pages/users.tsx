import { usersResource } from "@admin-core";
import { CrudPage } from "../components/crud";

export function UsersPage() {
  return <CrudPage resource={usersResource} />;
}
