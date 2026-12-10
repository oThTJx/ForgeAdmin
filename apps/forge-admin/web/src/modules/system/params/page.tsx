import { paramsResource } from "@/core";
import { CrudModalPage } from "@/ui/crud/page";

export default function ParamsPage() {
  return <CrudModalPage resource={paramsResource} />;
}
