import { paramsResource } from "@/core";
import { CrudModalPage } from "./crud-page";

export function ParamsPage() {
  return <CrudModalPage resource={paramsResource} />;
}
