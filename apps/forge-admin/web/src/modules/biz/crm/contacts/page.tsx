import { crmContactsResource } from "@/core/resources/resource-registry";
import { CrudModalPage } from "@/ui/crud/page";

export default function CrmContactsPage() {
  return <CrudModalPage resource={crmContactsResource} />;
}
