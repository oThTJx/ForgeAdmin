import { paramsResource } from "@/admin";
import { CrudModalPage } from "./crud-page";

export function ParamsPage() {
  return <CrudModalPage resource={paramsResource} />;
}
