import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, render, screen, waitFor } from "@testing-library/react";
import type { ReactNode } from "react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { bindCrudHttp } from "@/core/crud/http";
import { usePermissionCodes } from "@/core/crud/use-permission-codes";

const permissionCodes = vi.hoisted(() => vi.fn());

function Probe() {
  const { codes, reload } = usePermissionCodes();
  return (
    <>
      <span>{codes.join(",")}</span>
      <button type="button" onClick={() => void reload()}>
        reload
      </button>
    </>
  );
}

describe("usePermissionCodes", () => {
  beforeEach(() => {
    permissionCodes.mockReset().mockResolvedValue({
      data: ["system.user.read"],
    });
    bindCrudHttp({
      get: permissionCodes,
      post: vi.fn(),
      del: vi.fn(),
    } as never);
  });

  it("shares one request across consumers and reloads explicitly", async () => {
    const client = new QueryClient();
    const wrapper = ({ children }: { children: ReactNode }) => (
      <QueryClientProvider client={client}>{children}</QueryClientProvider>
    );

    render(
      <>
        <Probe />
        <Probe />
      </>,
      { wrapper },
    );

    expect((await screen.findAllByText("system.user.read")).length).toBe(2);
    expect(permissionCodes).toHaveBeenCalledTimes(1);

    await act(async () => {
      screen.getAllByRole("button", { name: "reload" })[0].click();
    });
    await waitFor(() => expect(permissionCodes).toHaveBeenCalledTimes(2));
  });
});
