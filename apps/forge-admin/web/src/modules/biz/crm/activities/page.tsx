import { crmActivitiesResource } from "@/core";
import { CrudModalPage } from "@/ui/crud/page";

export default function CrmActivitiesPage() {
  return <CrudModalPage resource={crmActivitiesResource} />;
}
