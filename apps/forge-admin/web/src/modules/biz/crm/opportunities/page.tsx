import { crmOpportunitiesResource } from "@/core";
import { CrudModalPage } from "@/ui/crud/page";

export default function CrmOpportunitiesPage() {
  return <CrudModalPage resource={crmOpportunitiesResource} />;
}
