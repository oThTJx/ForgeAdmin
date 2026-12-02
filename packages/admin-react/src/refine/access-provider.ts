import type { AccessProvider as CoreAccessProvider } from "@forge/admin-core";

/**
 * Refine access-control provider over the headless AccessProvider.
 */
export function createRefineAccessProvider(access: CoreAccessProvider) {
  return {
    can: async ({
      resource,
      action,
      params,
    }: {
      resource?: string;
      action: string;
      params?: { permission?: string };
    }) => {
      if (params?.permission) {
        return { can: await access.canPermission(params.permission) };
      }
      if (!resource) return { can: true };
      if (resource === "audit") {
        return { can: await access.canPermission("audit.read") };
      }
      return { can: await access.can(resource, action) };
    },
  };
}

export type RefineAccessProvider = ReturnType<
  typeof createRefineAccessProvider
>;
