import {
  type AccessProvider,
  type AdminApiClient,
  type AdminResourceRuntime,
  type AuthProvider,
  type SavedViewProvider,
} from "@/admin";
import { createContext } from "react";
import type { RefineAccessProvider } from "./refine/access-provider";
import type { RefineAuthProvider } from "./refine/auth-provider";
import type { RefineDataProvider } from "./refine/data-provider";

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

export const AdminContext = createContext<AdminServices | null>(null);
