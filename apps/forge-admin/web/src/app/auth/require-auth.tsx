import { Navigate, useLocation } from "react-router";
import type { ReactNode } from "react";
import { hasSessionHint } from "@/core/auth/session-hint";
import { useAuth } from "@/runtime/auth/auth-provider";

/**
 * Gate for the authenticated shell. Cold guests (no session hint) skip `/auth/me`
 * entirely so guest visits stay console-clean.
 */
export function RequireAuth({ children }: { children: ReactNode }) {
  const location = useLocation();
  const { isAuthenticated, isLoading, identity } = useAuth();

  if (!hasSessionHint()) {
    return <Navigate to="/login" replace state={{ from: location.pathname }} />;
  }

  if (isLoading) {
    return <div className="fa-auth-loading" aria-busy="true" />;
  }

  if (!isAuthenticated) {
    return <Navigate to="/login" replace state={{ from: location.pathname }} />;
  }

  if (
    identity?.must_change_password &&
    location.pathname !== "/change-password"
  ) {
    return <Navigate to="/change-password" replace />;
  }

  return children;
}
