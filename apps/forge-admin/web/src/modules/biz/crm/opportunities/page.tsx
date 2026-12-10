import { crmOpportunitiesResource } from "@/core/resources/resource-registry";
import { CrudModalPage } from "@/ui/crud/page";

export default function CrmOpportunitiesPage() {
  return <CrudModalPage resource={crmOpportunitiesResource} />;
}
