import { DIALOG_WIDTHS, rolesResource } from "@/admin";
import { CrudDrawerPage } from "./crud-page";

export function RolesPage() {
  return (
    <CrudDrawerPage
      resource={rolesResource}
      formWidth={DIALOG_WIDTHS.formDrawerWide}
      // Builtin roles are server-owned: the API rejects every mutation with
      // `403 builtin_role_immutable`, so the form opens read-only.
      isRowReadOnly={(row) => row.builtin === true}
    />
  );
}
