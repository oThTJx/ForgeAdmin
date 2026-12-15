import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useState,
  type ReactNode,
} from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useNavigate } from "react-router";
import type { LoginVars } from "@/core/platform/types";
import {
  IDENTITY_QUERY_KEY,
  IDENTITY_STALE_TIME_MS,
  invalidateBoundMe,
  loadShellIdentity,
  syncLocale,
  type ShellIdentity,
} from "@/core/auth/identity-query";
import { setAdminTenantContext } from "@/core/auth/tenant-context";
import {
  clearSessionHint,
  hasSessionHint,
  markSessionHint,
} from "@/core/auth/session-hint";
import { authApi, client } from "@/runtime/forge-client";
import { clearQueryCache } from "@/runtime/query-cache";
import { createSessionLoss } from "@/runtime/auth/session-loss";

type AuthContextValue = {
  identity: ShellIdentity | null;
  isLoading: boolean;
  isAuthenticated: boolean;
  login: (vars: LoginVars) => Promise<void>;
  logout: () => Promise<void>;
  refetch: () => void;
};

const AuthContext = createContext<AuthContextValue | null>(null);

export function AuthProvider({ children }: { children: ReactNode }) {
  const queryClient = useQueryClient();
  const navigate = useNavigate();
  const [sessionActive, setSessionActive] = useState(() => hasSessionHint());

  const identityQuery = useQuery({
    queryKey: IDENTITY_QUERY_KEY,
    queryFn: loadShellIdentity,
    enabled: sessionActive,
    staleTime: IDENTITY_STALE_TIME_MS,
    refetchOnMount: false,
    retry: false,
  });

  useEffect(() => {
    if (!sessionActive || !identityQuery.isError) return;
    invalidateBoundMe();
    setAdminTenantContext(undefined);
    clearSessionHint();
    clearQueryCache();
    setSessionActive(false);
    void queryClient.removeQueries({ queryKey: IDENTITY_QUERY_KEY });
  }, [identityQuery.isError, queryClient, sessionActive]);

  useEffect(() => {
    const handleUnauthorized = createSessionLoss({
      client,
      queryClient,
      navigate,
      clearSessionHint: () => {
        clearSessionHint();
        setSessionActive(false);
      },
      clearQueryCache,
      invalidateMe: () => invalidateBoundMe(),
    });
    client.setUnauthorizedHandler(handleUnauthorized);
    return () => client.setUnauthorizedHandler(undefined);
  }, [navigate, queryClient]);

  const login = useCallback(
    async (vars: LoginVars) => {
      const res = await authApi.login(vars);
      if (res.mfa_required) {
        const err = new Error("mfa_required") as Error & {
          code?: string;
          pending_token?: string;
          factors?: string[];
        };
        err.code = "mfa_required";
        err.pending_token = res.pending_token;
        err.factors = res.factors;
        throw err;
      }
      if (res.tenant_selection_required) {
        const err = new Error("tenant_selection_required") as Error & {
          code?: string;
          tenants?: Array<{ id: string; name: string }>;
        };
        err.code = "tenant_selection_required";
        err.tenants = res.tenants ?? [];
        throw err;
      }
      markSessionHint();
      setSessionActive(true);
      client.resetUnauthorizedLatch();
      const me = await authApi.me().catch(() => null);
      if (me) {
        await syncLocale(me);
        const shell: ShellIdentity = {
          ...me,
          id: me.id ?? "me",
          displayName: me.display_name ?? me.username ?? "user",
        };
        queryClient.setQueryData(IDENTITY_QUERY_KEY, shell);
      }
      const applications = res.applications ?? [];
      if (res.app_selection_required || applications.length > 1) {
        navigate("/select-app", { replace: true });
        return;
      }
      navigate(applications[0]?.home_path ?? "/dashboard", { replace: true });
    },
    [navigate, queryClient],
  );

  const logout = useCallback(async () => {
    await authApi.logout();
    setAdminTenantContext(undefined);
    clearSessionHint();
    clearQueryCache();
    setSessionActive(false);
    void queryClient.removeQueries({ queryKey: IDENTITY_QUERY_KEY });
    navigate("/login", { replace: true });
  }, [navigate, queryClient]);

  const refetch = useCallback(() => {
    void identityQuery.refetch();
  }, [identityQuery]);

  const value = useMemo<AuthContextValue>(() => {
    const identity = identityQuery.data ?? null;
    const isAuthenticated = Boolean(sessionActive && identity && !identityQuery.isError);
    return {
      identity,
      isLoading: sessionActive && identityQuery.isLoading,
      isAuthenticated,
      login,
      logout,
      refetch,
    };
  }, [
    identityQuery.data,
    identityQuery.isError,
    identityQuery.isLoading,
    login,
    logout,
    refetch,
    sessionActive,
  ]);

  return <AuthContext.Provider value={value}>{children}</AuthContext.Provider>;
}

export function useAuth(): AuthContextValue {
  const ctx = useContext(AuthContext);
  if (!ctx) {
    throw new Error("useAuth must be used within AuthProvider");
  }
  return ctx;
}
