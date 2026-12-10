import { crmCustomersResource } from "@/core/resources/resource-registry";
import { CrudModalPage } from "@/ui/crud/page";

export default function CrmCustomersPage() {
  return <CrudModalPage resource={crmCustomersResource} />;
}
