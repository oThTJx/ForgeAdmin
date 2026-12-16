import { CrudModalPage } from "@/ui/crud/page";
import { usersResource } from "@/core/resources/resource-registry";
import { ProductAccess } from "./ProductAccess";

/** Role ids carried by a users list row (`role_ids` many-to-many column). */
function roleIdsOf(row: Record<string, unknown>): string[] {
  const value = row.role_ids;
  return Array.isArray(value) ? value.map((id) => String(id)) : [];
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
      extraActions={(row) => <ProductAccess roleIds={roleIdsOf(row)} />}
    />
  );
}
