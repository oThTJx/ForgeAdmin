import { crmContactsResource } from "@/core";
import { CrudModalPage } from "@/ui/crud/page";

export default function CrmContactsPage() {
  return <CrudModalPage resource={crmContactsResource} />;
}
