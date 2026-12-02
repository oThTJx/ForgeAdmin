import {
  AdminApiError,
  type AuthProvider as CoreAuthProvider,
  type Identity,
  type LoginVars,
} from "@forge/admin-core";

export type RefineAuthOptions = {
  /** Called after a successful login/check so shells can sync locale, etc. */
  onIdentity?: (identity: Identity) => void | Promise<void>;
  loginRedirect?: string;
  logoutRedirect?: string;
};

/**
 * Refine auth provider over the headless cookie-session AuthProvider.
 */
export function createRefineAuthProvider(
  auth: CoreAuthProvider,
  options: RefineAuthOptions = {},
) {
  const loginRedirect = options.loginRedirect ?? "/dashboard";
  const logoutRedirect = options.logoutRedirect ?? "/login";

  return {
    login: async (vars: LoginVars) => {
      await auth.login(vars);
      const me = await auth.me(true).catch(() => null);
      if (me) await options.onIdentity?.(me);
      return { success: true, redirectTo: loginRedirect };
    },
    logout: async () => {
      await auth.logout();
      return { success: true, redirectTo: logoutRedirect };
    },
    check: async () => {
      try {
        const me = await auth.me();
        await options.onIdentity?.(me);
        return { authenticated: true };
      } catch {
        auth.invalidate();
        return { authenticated: false, redirectTo: logoutRedirect };
      }
    },
    getIdentity: async () => {
      const me = await auth.me();
      return {
        ...me,
        id: me.id ?? "me",
        name: me.username ?? me.display_name ?? "user",
        permissions: me.permissions ?? [],
      };
    },
    onError: async (error: unknown) => {
      const status =
        error instanceof AdminApiError
          ? error.status
          : typeof error === "object" &&
              error &&
              ("status" in error || "statusCode" in error)
            ? Number(
                (error as { status?: number; statusCode?: number }).status ??
                  (error as { statusCode?: number }).statusCode,
              )
            : undefined;
      if (status === 401) {
        auth.invalidate();
        return { logout: true, redirectTo: logoutRedirect };
      }
      return { error: error as Error };
    },
  };
}

export type RefineAuthProvider = ReturnType<typeof createRefineAuthProvider>;
