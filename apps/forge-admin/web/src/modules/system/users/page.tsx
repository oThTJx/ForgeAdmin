import { CrudModalPage } from "@/ui/crud/page";
import { usersResource } from "@/core/resources/resource-registry";
import { UserAppGrants } from "./UserAppGrants";

export default function UsersPage() {
  const isProtectedUser = (row: Record<string, unknown>) =>
    Boolean(row.is_super_admin ?? row.builtin);
  return (
    <CrudModalPage
      resource={usersResource}
      isRowReadOnly={isProtectedUser}
      extraActions={(row) => <UserAppGrants userId={String(row.id)} />}
    />
  );
}
