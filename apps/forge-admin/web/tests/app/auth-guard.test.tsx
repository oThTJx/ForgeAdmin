/**
 * Pins current Refine-era auth guard behaviour before S4 removes Refine.
 * Task 22 must keep these three outcomes green.
 */
import { Authenticated, Refine } from "@refinedev/core";
import { cleanup, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { MemoryRouter, Navigate, Route, Routes, useLocation } from "react-router";
import { clearSessionHint, hasSessionHint, markSessionHint } from "@/core/auth/session-hint";

function PathProbe() {
  const location = useLocation();
  return <div data-testid="path">{location.pathname}</div>;
}

function ShellMarker() {
  return <div data-testid="shell">authenticated-shell</div>;
}

function LoginMarker() {
  // Mirrors LoginPage: a prior session hint redirects into the app.
  if (hasSessionHint()) {
    return <Navigate to="/dashboard" replace />;
  }
  return <div data-testid="login">login-page</div>;
}

type AuthCheck = () => Promise<{ authenticated: boolean; redirectTo?: string }>;

function renderGuard(opts: { initialPath: string; check: AuthCheck }) {
  return render(
    <MemoryRouter initialEntries={[opts.initialPath]}>
      <Refine
        authProvider={
          {
            check: opts.check,
            login: async () => ({ success: true }),
            logout: async () => ({ success: true }),
            onError: async () => ({}),
            getIdentity: async () => null,
          } as never
        }
        dataProvider={{ getList: async () => ({ data: [], total: 0 }) } as never}
        resources={[]}
        options={{
          disableTelemetry: true,
          disableRouteChangeHandler: true,
        }}
      >
        <Routes>
          <Route path="/login" element={<LoginMarker />} />
          <Route
            path="/*"
            element={
              <Authenticated key="authenticated" fallback={<Navigate to="/login" replace />}>
                <ShellMarker />
              </Authenticated>
            }
          />
        </Routes>
        <PathProbe />
      </Refine>
    </MemoryRouter>,
  );
}

describe("auth guard (pre-Refine-removal baseline)", () => {
  beforeEach(() => {
    clearSessionHint();
  });

  afterEach(() => {
    cleanup();
    clearSessionHint();
    vi.restoreAllMocks();
  });

  it("sends an unauthenticated deep link to /login", async () => {
    renderGuard({
      initialPath: "/system/users",
      check: async () => ({ authenticated: false, redirectTo: "/login" }),
    });

    await waitFor(() => {
      expect(screen.getByTestId("path").textContent).toBe("/login");
    });
    expect(screen.queryByTestId("shell")).toBeNull();
    expect(screen.getByTestId("login")).toBeTruthy();
  });

  it("redirects a hinted session on /login to /dashboard", async () => {
    markSessionHint();
    expect(hasSessionHint()).toBe(true);

    renderGuard({
      initialPath: "/login",
      check: async () => ({ authenticated: true }),
    });

    await waitFor(() => {
      expect(screen.getByTestId("path").textContent).toBe("/dashboard");
      expect(screen.getByTestId("shell")).toBeTruthy();
    });
  });

  it("does not render the shell when /auth/me check fails with 401", async () => {
    markSessionHint();
    renderGuard({
      initialPath: "/dashboard",
      check: async () => {
        // Same outcome as forgeAuthProvider.check() after authApi.me() 401.
        return { authenticated: false, redirectTo: "/login" };
      },
    });

    await waitFor(() => {
      expect(screen.getByTestId("path").textContent).toBe("/login");
    });
    expect(screen.queryByTestId("shell")).toBeNull();
  });
});
