import { ordersResource } from "@admin-core";
import { CrudPage } from "./crud-page";

export function OrderList() {
  return <CrudPage resource={ordersResource} />;
}
