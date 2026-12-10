import { crmOpportunitiesResource } from "@/core";
import { CrudModalPage } from "@/pages/crud-page";

export default function CrmOpportunitiesPage() {
  return <CrudModalPage resource={crmOpportunitiesResource} />;
}
