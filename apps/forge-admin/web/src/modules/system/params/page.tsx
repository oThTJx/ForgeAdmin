import { paramsResource } from "@/core/resources/resource-registry";
import { CrudModalPage } from "@/ui/crud/page";

export default function ParamsPage() {
  return <CrudModalPage resource={paramsResource} />;
}
