import { crmContactsResource } from "@/core";
import { CrudModalPage } from "@/pages/crud-page";

export default function CrmContactsPage() {
  return <CrudModalPage resource={crmContactsResource} />;
}
