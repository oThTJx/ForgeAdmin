import { DIALOG_WIDTHS } from "@/core/platform/dialogs";
import { rolesResource } from "@/core/resources/resource-registry";
import { CrudDrawerPage } from "@/ui/crud/page";

export default function RolesPage() {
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
