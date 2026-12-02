import { paramsResource } from "@forge/admin-core";
import { CrudPage } from "../components/crud";

export function ParamsPage() {
  return <CrudPage resource={paramsResource} />;
}
