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
import AssistantPage from "../../src/modules/ops/assistant/page";

const mocks = vi.hoisted(() => ({
  listConversations: vi.fn(),
  getConversation: vi.fn(),
  renameConversation: vi.fn(),
  deleteConversation: vi.fn(),
  startTurn: vi.fn(),
  regenerateConversation: vi.fn(),
  listEvents: vi.fn(),
  approve: vi.fn(),
  cancel: vi.fn(),
  writeText: vi.fn(),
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
      regenerateConversation: mocks.regenerateConversation,
      listEvents: mocks.listEvents,
      approve: mocks.approve,
      cancel: mocks.cancel,
    },
  },
}));

function pageTree(initialPath = "/ops/assistant?c=c1") {
  const queryClient = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  return (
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
  );
}

describe("assistant message actions", () => {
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
    Object.defineProperty(navigator, "clipboard", {
      configurable: true,
      value: { writeText: mocks.writeText },
    });
    await i18n.changeLanguage("en-US");
  });

  beforeEach(() => {
    mocks.listConversations.mockReset().mockResolvedValue({
      items: [
        {
          conversation_id: "c1",
          summary: "Chat",
          updated_at_unix: 1,
          message_count: 2,
          active_run_id: null,
          active_run_status: null,
        },
      ],
      next_before: null,
    });
    mocks.getConversation.mockReset().mockResolvedValue({
      conversation_id: "c1",
      summary: "Chat",
      active_run_id: null,
      active_run_status: null,
      messages: [
        {
          message_seq: 1,
          role: "user",
          payload: { content: "original question" },
        },
        {
          message_seq: 2,
          role: "assistant",
          payload: { content: "assistant answer" },
        },
      ],
    });
    mocks.regenerateConversation.mockReset().mockResolvedValue({
      conversation_id: "c1",
      run_id: "r-regen",
      status: "done",
    });
    mocks.startTurn.mockReset().mockResolvedValue({
      conversation_id: "c1",
      run_id: "r-edit",
      status: "done",
    });
    mocks.cancel.mockReset().mockResolvedValue({ ok: true });
    mocks.listEvents.mockReset().mockResolvedValue({ events: [] });
    mocks.writeText.mockReset().mockResolvedValue(undefined);
  });

  afterEach(cleanup);

  it("copies the assistant text exactly", async () => {
    render(pageTree());
    await waitFor(() => screen.getByText("assistant answer"));
    fireEvent.click(screen.getByTestId("assistant-action-copy"));
    await waitFor(() => {
      expect(mocks.writeText).toHaveBeenCalledWith("assistant answer");
    });
  });

  it("regenerates without sending a new user turn payload", async () => {
    render(pageTree());
    await waitFor(() => screen.getByTestId("assistant-action-regenerate"));
    fireEvent.click(screen.getByTestId("assistant-action-regenerate"));
    await waitFor(() => {
      expect(mocks.regenerateConversation).toHaveBeenCalledWith("c1");
    });
    expect(mocks.startTurn).not.toHaveBeenCalled();
  });

  it("edits by prefilling the composer and sending a new turn", async () => {
    render(pageTree());
    await waitFor(() => screen.getByTestId("assistant-action-edit"));
    fireEvent.click(screen.getByTestId("assistant-action-edit"));
    const input = await waitFor(
      () => screen.getByTestId("assistant-composer-input") as HTMLInputElement,
    );
    await waitFor(() => {
      expect(input.value).toBe("original question");
    });
    fireEvent.click(screen.getByTestId("assistant-composer-send"));
    await waitFor(() => {
      expect(mocks.startTurn).toHaveBeenCalledWith(
        "c1",
        expect.objectContaining({ message: "original question" }),
      );
    });
  });

  it("shows stop while a run is active and cancels it", async () => {
    mocks.getConversation.mockResolvedValue({
      conversation_id: "c1",
      summary: "Chat",
      active_run_id: "r-active",
      active_run_status: "awaiting_model",
      messages: [
        {
          message_seq: 1,
          role: "user",
          payload: { content: "q" },
        },
      ],
    });
    render(pageTree());
    await waitFor(() => screen.getByTestId("assistant-action-stop"));
    fireEvent.click(screen.getByTestId("assistant-action-stop"));
    await waitFor(() => {
      expect(mocks.cancel).toHaveBeenCalledWith("r-active");
    });
  });
});
