import { crmProductsResource } from "@/core";
import { CrudModalPage } from "@/pages/crud-page";

export default function CrmProductsPage() {
  return <CrudModalPage resource={crmProductsResource} />;
}
