import { paramsResource } from "@admin-core";
import { CrudPage } from "./crud-page";

export function ParamsPage() {
  return <CrudPage resource={paramsResource} />;
}
