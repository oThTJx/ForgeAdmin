import { crmProductsResource } from "@/core/resources/resource-registry";
import { CrudModalPage } from "@/ui/crud/page";

export default function CrmProductsPage() {
  return <CrudModalPage resource={crmProductsResource} />;
}
