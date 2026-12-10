import { crmCustomersResource } from "@/core";
import { CrudModalPage } from "@/pages/crud-page";

export default function CrmCustomersPage() {
  return <CrudModalPage resource={crmCustomersResource} />;
}
