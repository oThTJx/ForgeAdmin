import {
  crmActivitiesResource,
  crmContactsResource,
  crmCustomersResource,
  crmOpportunitiesResource,
  crmProductsResource,
} from "@/admin";
import { CrudModalPage } from "./crud-page";

export function CrmCustomersPage() {
  return <CrudModalPage resource={crmCustomersResource} />;
}

export function CrmContactsPage() {
  return <CrudModalPage resource={crmContactsResource} />;
}

export function CrmOpportunitiesPage() {
  return <CrudModalPage resource={crmOpportunitiesResource} />;
}

export function CrmActivitiesPage() {
  return <CrudModalPage resource={crmActivitiesResource} />;
}

export function CrmProductsPage() {
  return <CrudModalPage resource={crmProductsResource} />;
}
