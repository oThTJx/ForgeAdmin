import { paramsResource } from "@admin-core";
import { CrudPage } from "../components/crud";

export function ParamsPage() {
  return <CrudPage resource={paramsResource} />;
}
