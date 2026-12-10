import { crmActivitiesResource } from "@/core";
import { CrudModalPage } from "@/pages/crud-page";

export default function CrmActivitiesPage() {
  return <CrudModalPage resource={crmActivitiesResource} />;
}
