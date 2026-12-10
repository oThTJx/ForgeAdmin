import { usersResource } from "@/core/resources/resource-registry";
import { CrudModalPage } from "@/ui/crud/page";

/**
 * The seeded `admin` account is server-owned (the API answers
 * `403 builtin_user_protected` and `403 last_super_admin`), so the row actions
 * stay disabled instead of failing after the fact.
 */
function isProtectedUser(row: Record<string, unknown>): boolean {
  return row.username === "admin" || row.id === "admin";
}

export default function UsersPage() {
  return <CrudModalPage resource={usersResource} isRowReadOnly={isProtectedUser} />;
}
