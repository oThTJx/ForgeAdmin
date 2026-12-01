import { deptsResource } from "@admin-core";
import { CrudPage } from "../components/crud";

export function DeptsPage() {
  return <CrudPage resource={deptsResource} tree />;
}
