import { Refine } from "@refinedev/core";
import { act, render, screen, waitFor } from "@testing-library/react";
import { Activity } from "react";
import { describe, expect, it, vi } from "vitest";
import { useIdentity } from "@/admin";

function IdentityProbe() {
  const { data } = useIdentity<{ name?: string }>();
  return <span>{data?.name ?? "pending"}</span>;
}

function IdentityHost({
  mode,
  getIdentity,
}: {
  mode: "visible" | "hidden";
  getIdentity: () => Promise<{ name: string }>;
}) {
  return (
    <Refine
      authProvider={{ getIdentity } as never}
      dataProvider={{ getList: async () => ({ data: [], total: 0 }) } as never}
      resources={[]}
      options={{
        disableTelemetry: true,
        disableRouteChangeHandler: true,
      }}
    >
      <Activity mode={mode}>
        <IdentityProbe />
      </Activity>
    </Refine>
  );
}

describe("identity query", () => {
  it("does not refetch when a hidden activity pane becomes visible again", async () => {
    let calls = 0;
    const getIdentity = vi.fn(async () => ({ name: `admin-${++calls}` }));
    const tree = (mode: "visible" | "hidden") => (
      <IdentityHost mode={mode} getIdentity={getIdentity} />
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
      const getIdentity = vi.fn(async () => ({ name: `admin-${++calls}` }));
      const tree = (mode: "visible" | "hidden") => (
        <IdentityHost mode={mode} getIdentity={getIdentity} />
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
