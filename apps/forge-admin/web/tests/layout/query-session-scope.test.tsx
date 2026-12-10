import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { render, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { QuerySessionScope } from "../../src/layout/QuerySessionScope";

vi.mock("@/core/auth/identity", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/core/auth/identity")>();
  return {
    ...actual,
    useIdentity: () => ({ data: { id: "user-b" }, isLoading: false }),
  };
});

describe("QuerySessionScope", () => {
  afterEach(() => sessionStorage.clear());

  it("clears query data when the authenticated identity changes", async () => {
    sessionStorage.setItem("forge_query_scope_user", "user-a");
    const client = new QueryClient();
    client.setQueryData(["private"], { owner: "user-a" });

    render(
      <QueryClientProvider client={client}>
        <QuerySessionScope>
          <div>app</div>
        </QuerySessionScope>
      </QueryClientProvider>,
    );

    await waitFor(() => expect(client.getQueryData(["private"])).toBeUndefined());
    expect(sessionStorage.getItem("forge_query_scope_user")).toBe("user-b");
  });
});
