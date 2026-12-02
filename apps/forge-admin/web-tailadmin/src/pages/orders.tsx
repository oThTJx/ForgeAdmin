import { ordersResource } from "@forge/admin-core";
import { CrudPage } from "../components/crud";

export function OrderList() {
  return <CrudPage resource={ordersResource} />;
}
