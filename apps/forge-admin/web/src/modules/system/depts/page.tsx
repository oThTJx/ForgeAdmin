import { deptsResource } from "@/core/resources/resource-registry";
import { CrudModalPage } from "@/ui/crud/page";

export default function DeptsPage() {
  return <CrudModalPage resource={deptsResource} tree parentField="parent_id" />;
}
