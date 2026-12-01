import { ordersResource } from "@admin-core";
import { CrudPage } from "../components/crud";

export function OrderList() {
  return <CrudPage resource={ordersResource} />;
}
