import { deptsResource } from "@forge/admin-core";
import { CrudPage } from "../components/crud";

export function DeptsPage() {
  return <CrudPage resource={deptsResource} tree />;
}
