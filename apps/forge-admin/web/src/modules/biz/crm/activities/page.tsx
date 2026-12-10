import { crmActivitiesResource } from "@/core/resources/resource-registry";
import { CrudModalPage } from "@/ui/crud/page";

export default function CrmActivitiesPage() {
  return <CrudModalPage resource={crmActivitiesResource} />;
}
