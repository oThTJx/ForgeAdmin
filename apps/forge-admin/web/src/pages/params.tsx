import { paramsResource } from "@/admin";
import { CrudPage } from "./crud-page";

export function ParamsPage() {
  return <CrudPage resource={paramsResource} />;
}
