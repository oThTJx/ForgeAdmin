import { crmProductsResource } from "@/core";
import { CrudModalPage } from "@/ui/crud/page";

export default function CrmProductsPage() {
  return <CrudModalPage resource={crmProductsResource} />;
}
