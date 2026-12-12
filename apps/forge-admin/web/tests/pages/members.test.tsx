import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { App, ConfigProvider } from "antd";
import { Activity } from "react";
import { I18nextProvider } from "react-i18next";
import { beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "@/core/i18n";
import MembersPage from "../../src/modules/member/users/page";

const listMembers = vi.fn(async ({ page = 1, pageSize = 20 }) => ({
  data: Array.from({ length: Math.min(pageSize, 60 - (page - 1) * pageSize) }, (_, index) => ({
    id: `member-${(page - 1) * pageSize + index + 1}`,
    mobile: `1380000${String((page - 1) * pageSize + index + 1).padStart(4, "0")}`,
    nickname: `Member ${(page - 1) * pageSize + index + 1}`,
    status: "active",
  })),
  total: 60,
}));
const getMember = vi.fn(async (id: string) => ({
  data: {
    id,
    mobile: "13800000001",
    nickname: "Member 1",
    status: "active",
    test_only: false,
  },
}));
const setTestOnly = vi.fn(async (id: string, testOnly: boolean) => ({
  data: {
    id,
    mobile: "13800000001",
    nickname: "Member 1",
    status: "active",
    test_only: testOnly,
  },
}));

vi.mock("@/runtime/forge-client", () => ({
  client: {
    get: async () => ({ data: [] }),
    post: async () => ({ data: null }),
    delete: async () => ({ ok: true }),
  },
  adminApi: {
    members: {
      list: (query: { page?: number; pageSize?: number; q?: string }) => listMembers(query),
      get: (id: string) => getMember(id),
      setTestOnly: (id: string, testOnly: boolean) => setTestOnly(id, testOnly),
    },
  },
}));

vi.mock("@/core/auth/identity", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/core/auth/identity")>()),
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
    getMember.mockClear();
    setTestOnly.mockClear();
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
      expect.objectContaining({ page: 1, pageSize: 20 }),
    );

    const next = document.querySelector(".ant-pagination-next button") as HTMLButtonElement | null;
    expect(next).toBeTruthy();
    fireEvent.click(next!);

    await waitFor(() =>
      expect(listMembers).toHaveBeenLastCalledWith(
        expect.objectContaining({ page: 2, pageSize: 20 }),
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

  it(
    "marks a member as test-only from the detail drawer",
    async () => {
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
    fireEvent.click(await screen.findByText("Member 1"));
    fireEvent.click(await screen.findByRole("button", { name: "Mark as test-only" }));
      await waitFor(() => expect(getMember).toHaveBeenCalledWith("member-1"));
      await waitFor(() =>
        expect(setTestOnly).toHaveBeenCalledWith("member-1", true),
      );
    },
    60_000,
  );
});
