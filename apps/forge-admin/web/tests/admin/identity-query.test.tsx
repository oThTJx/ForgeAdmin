import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, render, screen, waitFor } from "@testing-library/react";
import { Activity } from "react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { useIdentity } from "@/core/auth/identity";
import { bindIdentityAuthApi } from "@/core/auth/identity-query";
import { markSessionHint, clearSessionHint } from "@/core/auth/session-hint";
import { ADMIN_QUERY_CLIENT_CONFIG } from "@/runtime/query-client";

const getIdentity = vi.hoisted(() => vi.fn());

function IdentityProbe() {
  const { data } = useIdentity<{ name?: string }>();
  return <span>{data?.name ?? "pending"}</span>;
}

describe("identity query", () => {
  beforeEach(() => {
    clearSessionHint();
    markSessionHint();
    getIdentity.mockReset();
    bindIdentityAuthApi({
      me: () => getIdentity(),
      invalidateMe: vi.fn(),
    } as never);
  });

  it("does not refetch when a hidden activity pane becomes visible again", async () => {
    let calls = 0;
    getIdentity.mockImplementation(async () => ({
      id: "1",
      username: `admin-${++calls}`,
      display_name: `admin-${calls}`,
    }));

    const client = new QueryClient(ADMIN_QUERY_CLIENT_CONFIG);
    const tree = (mode: "visible" | "hidden") => (
      <QueryClientProvider client={client}>
        <Activity mode={mode}>
          <IdentityProbe />
        </Activity>
      </QueryClientProvider>
    );
    const view = render(tree("visible"));

    await waitFor(() => expect(screen.getByText("admin-1")).toBeTruthy());

    await act(async () => {
      view.rerender(tree("hidden"));
    });
    await act(async () => {
      view.rerender(tree("visible"));
      await new Promise((resolve) => setTimeout(resolve, 25));
    });

    expect(getIdentity).toHaveBeenCalledTimes(1);
  });

  it("does not refetch a stale identity when an activity pane resumes", async () => {
    vi.useFakeTimers({ toFake: ["Date"] });
    vi.setSystemTime(new Date("2026-12-08T00:00:00Z"));
    try {
      let calls = 0;
      getIdentity.mockImplementation(async () => ({
        id: "1",
        username: `admin-${++calls}`,
        display_name: `admin-${calls}`,
      }));

      const client = new QueryClient(ADMIN_QUERY_CLIENT_CONFIG);
      const tree = (mode: "visible" | "hidden") => (
        <QueryClientProvider client={client}>
          <Activity mode={mode}>
            <IdentityProbe />
          </Activity>
        </QueryClientProvider>
      );
      const view = render(tree("visible"));

      await waitFor(() => expect(screen.getByText("admin-1")).toBeTruthy());

      vi.setSystemTime(new Date("2026-12-08T00:06:00Z"));
      await act(async () => {
        view.rerender(tree("hidden"));
      });
      await act(async () => {
        view.rerender(tree("visible"));
        await new Promise((resolve) => setTimeout(resolve, 25));
      });

      expect(getIdentity).toHaveBeenCalledTimes(1);
    } finally {
      vi.useRealTimers();
    }
  });
});
