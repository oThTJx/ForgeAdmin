import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { App, ConfigProvider } from "antd";
import { Activity } from "react";
import { I18nextProvider } from "react-i18next";
import { beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "../../src/i18n";
import { MembersPage } from "../../src/pages/members";

const listMembers = vi.fn(async ({ start = 0, limit = 20 }) => ({
  data: Array.from({ length: Math.min(limit, 60 - start) }, (_, index) => ({
    id: `member-${start + index + 1}`,
    mobile: `1380000${String(start + index + 1).padStart(4, "0")}`,
    nickname: `Member ${start + index + 1}`,
    status: "active",
  })),
  total: 60,
}));

vi.mock("@/forge-client", () => ({
  client: {
    get: async () => ({ data: [] }),
    post: async () => ({ data: null }),
    delete: async () => ({ ok: true }),
  },
  adminApi: {
    members: {
      list: (query: { start?: number; limit?: number; q?: string }) => listMembers(query),
      get: async () => ({ data: null }),
      setTestOnly: async () => ({ data: null }),
    },
  },
}));

vi.mock("@/admin", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../../src/admin")>()),
  useIdentity: () => ({ data: { permissions: ["member.update"] } }),
}));

describe("MembersPage", () => {
  beforeAll(async () => {
    Object.defineProperty(window, "matchMedia", {
      writable: true,
      configurable: true,
      value: (query: string) => ({
        matches: false,
        media: query,
        onchange: null,
        addListener: () => undefined,
        removeListener: () => undefined,
        addEventListener: () => undefined,
        removeEventListener: () => undefined,
        dispatchEvent: () => false,
      }),
    });
    const getComputedStyle = window.getComputedStyle.bind(window);
    vi.spyOn(window, "getComputedStyle").mockImplementation((element) =>
      getComputedStyle(element),
    );
    await i18n.changeLanguage("en-US");
  });

  beforeEach(() => {
    listMembers.mockClear();
  });

  it("loads the requested server page instead of paginating only the first page locally", async () => {
    const queryClient = new QueryClient();
    render(
      <QueryClientProvider client={queryClient}>
        <I18nextProvider i18n={i18n}>
          <ConfigProvider>
            <App>
              <MembersPage />
            </App>
          </ConfigProvider>
        </I18nextProvider>
      </QueryClientProvider>,
    );

    await screen.findByText("Member 1");
    expect(listMembers).toHaveBeenLastCalledWith(
      expect.objectContaining({ start: 0, limit: 20 }),
    );

    const next = document.querySelector(".ant-pagination-next") as HTMLButtonElement | null;
    expect(next).toBeTruthy();
    fireEvent.click(next!);

    await waitFor(() =>
      expect(listMembers).toHaveBeenLastCalledWith(
        expect.objectContaining({ start: 20, limit: 20 }),
      ),
    );
    expect(await screen.findByText("Member 21")).toBeTruthy();
  });

  it("does not reload members when a hidden Activity becomes visible", async () => {
    const queryClient = new QueryClient();
    const tree = (mode: "visible" | "hidden") => (
      <QueryClientProvider client={queryClient}>
        <I18nextProvider i18n={i18n}>
          <ConfigProvider>
            <App>
              <Activity mode={mode}>
                <MembersPage />
              </Activity>
            </App>
          </ConfigProvider>
        </I18nextProvider>
      </QueryClientProvider>
    );

    const view = render(tree("visible"));
    await screen.findByText("Member 1");
    expect(listMembers).toHaveBeenCalledTimes(1);

    await act(async () => {
      view.rerender(tree("hidden"));
    });
    await act(async () => {
      view.rerender(tree("visible"));
      await new Promise((resolve) => setTimeout(resolve, 1000));
    });

    expect(listMembers).toHaveBeenCalledTimes(1);
  });
});
