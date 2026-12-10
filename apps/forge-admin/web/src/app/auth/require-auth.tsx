import { Navigate, useLocation } from "react-router";
import type { ReactNode } from "react";
import { hasSessionHint } from "@/core/auth/session-hint";
import { useAuth } from "@/runtime/auth/auth-provider";

/**
 * Gate for the authenticated shell. Cold guests (no session hint) skip `/auth/me`
 * entirely — same console-clean behaviour the Refine `<Authenticated>` path had.
 */
export function RequireAuth({ children }: { children: ReactNode }) {
  const location = useLocation();
  const { isAuthenticated, isLoading } = useAuth();

  if (!hasSessionHint()) {
    return <Navigate to="/login" replace state={{ from: location.pathname }} />;
  }

  if (isLoading) {
    return <div className="fa-auth-loading" aria-busy="true" />;
  }

  if (!isAuthenticated) {
    return <Navigate to="/login" replace state={{ from: location.pathname }} />;
  }

  return children;
}
