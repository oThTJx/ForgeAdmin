import { crmCustomersResource } from "@/core";
import { CrudModalPage } from "@/ui/crud/page";

export default function CrmCustomersPage() {
  return <CrudModalPage resource={crmCustomersResource} />;
}
