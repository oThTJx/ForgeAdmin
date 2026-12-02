import { deptsResource } from "@forge/admin-core";
import { CrudPage } from "./crud-page";

export function DeptsPage() {
  return <CrudPage resource={deptsResource} tree parentField="parent_id" />;
}
