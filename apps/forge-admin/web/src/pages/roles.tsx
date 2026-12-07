import { DIALOG_WIDTHS, rolesResource } from "@/admin";
import { CrudDrawerPage } from "./crud-page";

export function RolesPage() {
  return (
    <CrudDrawerPage
      resource={rolesResource}
      formWidth={DIALOG_WIDTHS.formDrawerWide}
    />
  );
}
