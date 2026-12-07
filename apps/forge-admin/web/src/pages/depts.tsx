import { deptsResource } from "@/admin";
import { CrudModalPage } from "./crud-page";

export function DeptsPage() {
  return <CrudModalPage resource={deptsResource} tree parentField="parent_id" />;
}
