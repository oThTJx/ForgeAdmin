import {
  createAccessProvider,
  createAdminApiClient,
  createAdminResourceRuntime,
  createAuthProvider,
  createSavedViewProvider,
  type AdminApiClient,
  type CreateAdminClientOptions,
} from "@/admin";
import { useMemo, type ReactNode } from "react";
import { AdminContext, type AdminServices } from "./context-store";
import {
  createRefineAccessProvider,
} from "./refine/access-provider";
import {
  createRefineAuthProvider,
  type RefineAuthOptions,
} from "./refine/auth-provider";
import { createRefineDataProvider } from "./refine/data-provider";

export type { AdminServices } from "./context-store";

export type AdminProviderProps = {
  children: ReactNode;
  clientOptions?: CreateAdminClientOptions;
  /** Optional pre-built client (tests / advanced shells). */
  client?: AdminApiClient;
  authOptions?: RefineAuthOptions;
};

export function AdminProvider({
  children,
  clientOptions,
  client: clientProp,
  authOptions,
}: AdminProviderProps) {
  const value = useMemo(() => {
    const client = clientProp ?? createAdminApiClient(clientOptions);
    const auth = createAuthProvider(client);
    const access = createAccessProvider(client);
    const resources = createAdminResourceRuntime(client);
    const savedViews = createSavedViewProvider(client);
    client.setUnauthorizedHandler(() => {
      auth.invalidate();
      access.invalidate();
      resources.invalidate();
      clientOptions?.onUnauthorized?.();
    });
    return {
      client,
      auth,
      access,
      resources,
      savedViews,
      dataProvider: createRefineDataProvider(client),
      authProvider: createRefineAuthProvider(auth, authOptions),
      accessProvider: createRefineAccessProvider(access),
    } satisfies AdminServices;
  }, [clientProp, clientOptions, authOptions]);

  return (
    <AdminContext.Provider value={value}>{children}</AdminContext.Provider>
  );
}
