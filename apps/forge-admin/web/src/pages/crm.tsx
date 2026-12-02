import {
  crmActivitiesResource,
  crmContactsResource,
  crmCustomersResource,
  crmOpportunitiesResource,
  crmProductsResource,
} from "@forge/admin-core";
import { CrudPage } from "./crud-page";

export function CrmCustomersPage() {
  return <CrudPage resource={crmCustomersResource} />;
}

export function CrmContactsPage() {
  return <CrudPage resource={crmContactsResource} />;
}

export function CrmOpportunitiesPage() {
  return <CrudPage resource={crmOpportunitiesResource} />;
}

export function CrmActivitiesPage() {
  return <CrudPage resource={crmActivitiesResource} />;
}

export function CrmProductsPage() {
  return <CrudPage resource={crmProductsResource} />;
}
