import { ordersResource } from "@/admin";
import { CrudPage } from "./crud-page";

export function OrderList() {
  return <CrudPage resource={ordersResource} />;
}
