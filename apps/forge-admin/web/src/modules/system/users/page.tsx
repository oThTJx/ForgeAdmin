import { CrudModalPage } from "@/ui/crud/page";
import { usersResource } from "@/core/resources/resource-registry";
import { ProductAccess } from "./ProductAccess";

/** Users list row id of an opened product-access report. */
function userIdOf(row: Record<string, unknown>): string {
  return String(row.id ?? "");
}

export default function UsersPage() {
  // Platform operators are the only frozen rows: `builtin` roles no longer
  // exist, so the flag is the whole protection rule.
  const isProtectedUser = (row: Record<string, unknown>) =>
    Boolean(row.is_super_admin);
  return (
    <CrudModalPage
      resource={usersResource}
      isRowReadOnly={isProtectedUser}
      extraActions={(row) => <ProductAccess userId={userIdOf(row)} />}
    />
  );
}
