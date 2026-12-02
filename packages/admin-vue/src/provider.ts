import {
  createAccessProvider,
  createAdminApiClient,
  createAdminResourceRuntime,
  createAuthProvider,
  createSavedViewProvider,
  type AccessProvider,
  type AdminApiClient,
  type AdminResourceRuntime,
  type AuthProvider,
  type CreateAdminClientOptions,
  type SavedViewProvider,
} from "@forge/admin-core";
import type { App, InjectionKey } from "vue";

export type AdminVueServices = {
  client: AdminApiClient;
  auth: AuthProvider;
  access: AccessProvider;
  resources: AdminResourceRuntime;
  savedViews: SavedViewProvider;
};

export const ADMIN_VUE_KEY: InjectionKey<AdminVueServices> = Symbol("forge.admin.vue");

export type InstallAdminVueOptions = {
  client?: AdminApiClient;
  clientOptions?: CreateAdminClientOptions;
};

/** Register Admin services on a Vue app (plugin-style). */
export function installAdminVue(
  app: App,
  options: InstallAdminVueOptions = {},
): AdminVueServices {
  const client = options.client ?? createAdminApiClient(options.clientOptions);
  const auth = createAuthProvider(client);
  const access = createAccessProvider(client);
  const resources = createAdminResourceRuntime(client);
  const savedViews = createSavedViewProvider(client);

  client.setUnauthorizedHandler(() => {
    auth.invalidate();
    access.invalidate();
    resources.invalidate();
    options.clientOptions?.onUnauthorized?.();
  });

  const services: AdminVueServices = {
    client,
    auth,
    access,
    resources,
    savedViews,
  };
  app.provide(ADMIN_VUE_KEY, services);
  return services;
}
