import { deptsResource } from "@/core";
import { CrudModalPage } from "@/pages/crud-page";

export default function DeptsPage() {
  return <CrudModalPage resource={deptsResource} tree parentField="parent_id" />;
}
