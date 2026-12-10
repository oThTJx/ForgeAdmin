import { paramsResource } from "@/core";
import { CrudModalPage } from "@/pages/crud-page";

export default function ParamsPage() {
  return <CrudModalPage resource={paramsResource} />;
}
