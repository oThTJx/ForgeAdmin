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
import {
  createContext,
  useContext,
  useMemo,
  type ReactNode,
} from "react";
import {
  createRefineAccessProvider,
  type RefineAccessProvider,
} from "./refine/access-provider";
import {
  createRefineAuthProvider,
  type RefineAuthOptions,
  type RefineAuthProvider,
} from "./refine/auth-provider";
import {
  createRefineDataProvider,
  type RefineDataProvider,
} from "./refine/data-provider";

export type AdminServices = {
  client: AdminApiClient;
  auth: AuthProvider;
  access: AccessProvider;
  resources: AdminResourceRuntime;
  savedViews: SavedViewProvider;
  dataProvider: RefineDataProvider;
  authProvider: RefineAuthProvider;
  accessProvider: RefineAccessProvider;
};

const AdminContext = createContext<AdminServices | null>(null);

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

export function useAdmin(): AdminServices {
  const ctx = useContext(AdminContext);
  if (!ctx) {
    throw new Error("useAdmin must be used within AdminProvider");
  }
  return ctx;
}
