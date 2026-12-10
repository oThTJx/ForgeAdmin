import type { AdminApiClient } from "@/core/http/client";

type CrudHttp = Pick<AdminApiClient, "get" | "post" | "del">;

let http: CrudHttp | null = null;
let componentKeys: readonly string[] = [];

/** Host binds the live admin client once at boot. */
export function bindCrudHttp(client: CrudHttp) {
  http = client;
}

export function crudHttp(): CrudHttp {
  if (!http) throw new Error("crud HTTP client is not bound");
  return http;
}

export function bindCrudComponentKeys(keys: readonly string[]) {
  componentKeys = keys;
}

export function crudComponentKeys(): readonly string[] {
  return componentKeys;
}
