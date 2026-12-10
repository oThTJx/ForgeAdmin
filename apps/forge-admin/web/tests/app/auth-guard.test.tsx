/**
 * Pins auth guard behaviour after S4 (app-owned AuthProvider + RequireAuth).
 */
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { MemoryRouter, Navigate, Route, Routes, useLocation } from "react-router";
import { RequireAuth } from "@/app/auth/require-auth";
import {
  clearSessionHint,
  hasSessionHint,
  markSessionHint,
} from "@/core/auth/session-hint";
import { bindIdentityAuthApi } from "@/core/auth/identity-query";
import { AuthProvider } from "@/runtime/auth/auth-provider";

const me = vi.hoisted(() => vi.fn());

vi.mock("@/runtime/forge-client", () => ({
  authApi: {
    me: (...args: unknown[]) => me(...args),
    login: vi.fn(),
    logout: vi.fn(),
    invalidateMe: vi.fn(),
  },
  client: {
    setUnauthorizedHandler: vi.fn(),
    resetUnauthorizedLatch: vi.fn(),
  },
}));

function PathProbe() {
  const location = useLocation();
  return <div data-testid="path">{location.pathname}</div>;
}

function ShellMarker() {
  return <div data-testid="shell">authenticated-shell</div>;
}

function LoginMarker() {
  if (hasSessionHint()) {
    return <Navigate to="/dashboard" replace />;
  }
  return <div data-testid="login">login-page</div>;
}

function renderGuard(initialPath: string) {
  const queryClient = new QueryClient({
    defaultOptions: { queries: { retry: false, refetchOnMount: false } },
  });
  return render(
    <QueryClientProvider client={queryClient}>
      <MemoryRouter initialEntries={[initialPath]}>
        <AuthProvider>
          <Routes>
            <Route path="/login" element={<LoginMarker />} />
            <Route
              path="/*"
              element={
                <RequireAuth>
                  <ShellMarker />
                </RequireAuth>
              }
            />
          </Routes>
          <PathProbe />
        </AuthProvider>
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

describe("auth guard", () => {
  beforeEach(() => {
    clearSessionHint();
    me.mockReset();
    bindIdentityAuthApi({
      me: (...args: unknown[]) => me(...args),
      invalidateMe: vi.fn(),
    } as never);
  });

  afterEach(() => {
    cleanup();
    clearSessionHint();
    vi.restoreAllMocks();
  });

  it("sends an unauthenticated deep link to /login", async () => {
    renderGuard("/system/users");

    await waitFor(() => {
      expect(screen.getByTestId("path").textContent).toBe("/login");
    });
    expect(screen.queryByTestId("shell")).toBeNull();
    expect(screen.getByTestId("login")).toBeTruthy();
    expect(me).not.toHaveBeenCalled();
  });

  it("redirects a hinted session on /login to /dashboard", async () => {
    markSessionHint();
    me.mockResolvedValue({ id: "u1", username: "admin" });
    expect(hasSessionHint()).toBe(true);

    renderGuard("/login");

    await waitFor(() => {
      expect(screen.getByTestId("path").textContent).toBe("/dashboard");
      expect(screen.getByTestId("shell")).toBeTruthy();
    });
  });

  it("does not render the shell when /auth/me check fails with 401", async () => {
    markSessionHint();
    me.mockRejectedValue(Object.assign(new Error("unauthorized"), { status: 401 }));

    renderGuard("/dashboard");

    await waitFor(() => {
      expect(screen.getByTestId("path").textContent).toBe("/login");
    });
    expect(screen.queryByTestId("shell")).toBeNull();
  });
});
