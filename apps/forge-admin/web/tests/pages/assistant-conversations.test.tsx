import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { App, ConfigProvider } from "antd";
import { I18nextProvider } from "react-i18next";
import { MemoryRouter, Route, Routes } from "react-router";
import {
  afterEach,
  beforeAll,
  beforeEach,
  describe,
  expect,
  it,
  vi,
} from "vitest";
import i18n from "@/core/i18n";
import { adminQueryKeys } from "@/core/query/keys";
import AssistantPage from "../../src/modules/ops/assistant/page";

const mocks = vi.hoisted(() => ({
  listConversations: vi.fn(),
  getConversation: vi.fn(),
  renameConversation: vi.fn(),
  deleteConversation: vi.fn(),
  startTurn: vi.fn(),
  listEvents: vi.fn(),
  approve: vi.fn(),
  cancel: vi.fn(),
}));

vi.mock("@/runtime/forge-client", () => ({
  API_URL: "http://localhost",
  adminApi: {
    assistant: {
      listConversations: mocks.listConversations,
      getConversation: mocks.getConversation,
      renameConversation: mocks.renameConversation,
      deleteConversation: mocks.deleteConversation,
      startTurn: mocks.startTurn,
      listEvents: mocks.listEvents,
      approve: mocks.approve,
      cancel: mocks.cancel,
    },
  },
}));

function pageTree(initialPath = "/ops/assistant") {
  const queryClient = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  return {
    queryClient,
    ui: (
      <QueryClientProvider client={queryClient}>
        <I18nextProvider i18n={i18n}>
          <ConfigProvider>
            <App>
              <MemoryRouter initialEntries={[initialPath]}>
                <Routes>
                  <Route path="/ops/assistant" element={<AssistantPage />} />
                </Routes>
              </MemoryRouter>
            </App>
          </ConfigProvider>
        </I18nextProvider>
      </QueryClientProvider>
    ),
  };
}

describe("assistant conversations rail", () => {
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
    await i18n.changeLanguage("en-US");
  });

  beforeEach(() => {
    mocks.listConversations.mockReset().mockResolvedValue({
      items: [
        {
          conversation_id: "c-old",
          summary: "Older chat",
          updated_at_unix: 100,
          message_count: 1,
          active_run_id: null,
          active_run_status: null,
        },
        {
          conversation_id: "c-new",
          summary: "Newest chat",
          updated_at_unix: 200,
          message_count: 2,
          active_run_id: null,
          active_run_status: null,
        },
      ],
      next_before: null,
    });
    mocks.getConversation.mockReset().mockImplementation(async (id: string) => ({
      conversation_id: id,
      summary: id === "c-new" ? "Newest chat" : "Older chat",
      active_run_id: null,
      active_run_status: null,
      messages:
        id === "c-new"
          ? [
              {
                message_seq: 1,
                role: "user",
                payload: { content: "hello from newest" },
              },
            ]
          : [
              {
                message_seq: 1,
                role: "user",
                payload: { content: "hello from older" },
              },
            ],
    }));
    mocks.renameConversation.mockReset().mockResolvedValue({ ok: true });
    mocks.deleteConversation.mockReset().mockResolvedValue({ ok: true });
    mocks.startTurn.mockReset();
    mocks.listEvents.mockReset().mockResolvedValue({ events: [] });
    mocks.approve.mockReset().mockResolvedValue({ ok: true });
    mocks.cancel.mockReset().mockResolvedValue({ ok: true });
  });

  afterEach(cleanup);

  it("renders the rail, selects a conversation, and loads its history", async () => {
    const { ui } = pageTree("/ops/assistant?c=c-new");
    render(ui);
    await waitFor(() => {
      expect(screen.getByTestId("assistant-conversation-list")).toBeTruthy();
    });
    expect(screen.getByText("Newest chat")).toBeTruthy();
    expect(screen.getByText("Older chat")).toBeTruthy();
    await waitFor(() => {
      expect(mocks.getConversation).toHaveBeenCalledWith("c-new");
    });
    await waitFor(() => {
      expect(screen.getByText("hello from newest")).toBeTruthy();
    });

    fireEvent.click(screen.getByText("Older chat"));
    await waitFor(() => {
      expect(mocks.getConversation).toHaveBeenCalledWith("c-old");
    });
    await waitFor(() => {
      expect(screen.getByText("hello from older")).toBeTruthy();
    });
  });

  it("creates a new ui-* conversation and focuses the composer", async () => {
    const { ui } = pageTree("/ops/assistant?c=c-new");
    render(ui);
    await waitFor(() => screen.getByTestId("assistant-conversation-new"));
    fireEvent.click(screen.getByTestId("assistant-conversation-new"));
    await waitFor(() => {
      const input = screen.getByTestId("assistant-composer-input") as HTMLInputElement;
      expect(document.activeElement === input || input === document.activeElement).toBe(
        true,
      );
    });
    const calls = mocks.getConversation.mock.calls.map((c) => String(c[0]));
    // Draft ui-* ids must not hit the server (they 404 until the first turn).
    expect(calls.some((id) => id.startsWith("ui-"))).toBe(false);
  });

  it("renames and deletes through the API and invalidates list keys", async () => {
    const { ui, queryClient } = pageTree("/ops/assistant?c=c-new");
    const invalidateSpy = vi.spyOn(queryClient, "invalidateQueries");
    render(ui);
    await waitFor(() => screen.getByTestId("assistant-conversation-menu-c-new"));

    fireEvent.click(screen.getByTestId("assistant-conversation-menu-c-new"));
    const renameItem = await waitFor(() =>
      screen.getByRole("menuitem", { name: /Rename/i }),
    );
    fireEvent.click(renameItem);
    await waitFor(() => screen.getByTestId("assistant-rename-input"));
    fireEvent.change(screen.getByTestId("assistant-rename-input"), {
      target: { value: "Renamed title" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Rename" }));
    await waitFor(() => {
      expect(mocks.renameConversation).toHaveBeenCalledWith("c-new", "Renamed title");
    });
    expect(invalidateSpy).toHaveBeenCalledWith({
      queryKey: adminQueryKeys.assistant.conversations(),
    });

    fireEvent.click(screen.getByTestId("assistant-conversation-menu-c-old"));
    const deleteItem = await waitFor(() =>
      screen.getByRole("menuitem", { name: /Delete/i }),
    );
    fireEvent.click(deleteItem);
    const confirmOk = await waitFor(() => {
      const buttons = screen.getAllByRole("button", { name: "Delete" });
      return buttons[buttons.length - 1]!;
    });
    fireEvent.click(confirmOk);
    await waitFor(() => {
      expect(mocks.deleteConversation).toHaveBeenCalledWith("c-old");
    });
  });

  it("falls back to a new conversation after deleting the selected one", async () => {
    const { ui } = pageTree("/ops/assistant?c=c-new");
    render(ui);
    await waitFor(() => screen.getByTestId("assistant-conversation-menu-c-new"));
    fireEvent.click(screen.getByTestId("assistant-conversation-menu-c-new"));
    const deleteItem = await waitFor(() =>
      screen.getByRole("menuitem", { name: /Delete/i }),
    );
    fireEvent.click(deleteItem);
    const confirmOk = await waitFor(() => {
      const buttons = screen.getAllByRole("button", { name: "Delete" });
      return buttons[buttons.length - 1]!;
    });
    fireEvent.click(confirmOk);
    await waitFor(() => {
      expect(mocks.deleteConversation).toHaveBeenCalledWith("c-new");
    });
    await waitFor(() => {
      const calls = mocks.getConversation.mock.calls.map((c) => String(c[0]));
      expect(calls.some((id) => id.startsWith("ui-"))).toBe(false);
    });
  });
});
