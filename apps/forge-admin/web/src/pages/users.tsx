import { usersResource } from "@/admin";
import { CrudModalPage } from "./crud-page";

export function UsersPage() {
  return <CrudModalPage resource={usersResource} />;
}
