import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { App, ConfigProvider } from "antd";
import { Activity } from "react";
import { I18nextProvider } from "react-i18next";
import {
  afterEach,
  beforeAll,
  beforeEach,
  describe,
  expect,
  it,
  vi,
} from "vitest";
import KbPage from "../../src/modules/ops/kb/page";
import i18n from "@/core/i18n";

const mocks = vi.hoisted(() => ({
  status: vi.fn(),
  search: vi.fn(),
  rebuild: vi.fn(),
}));

vi.mock("@/runtime/forge-client", () => ({
  adminApi: {
    kb: {
      status: mocks.status,
      search: mocks.search,
      rebuild: mocks.rebuild,
    },
  },
}));

function pageTree(
  queryClient = new QueryClient(),
  mode: "visible" | "hidden" = "visible",
) {
  return (
    <QueryClientProvider client={queryClient}>
      <I18nextProvider i18n={i18n}>
        <ConfigProvider>
          <App>
            <Activity mode={mode}>
              <KbPage />
            </Activity>
          </App>
        </ConfigProvider>
      </I18nextProvider>
    </QueryClientProvider>
  );
}

describe("KbPage", () => {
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
    mocks.status.mockReset().mockResolvedValue({
      enabled: true,
      tool: "kb_search",
      index: "forge-kb",
      index_exists: true,
      document_count: 3,
      last_rebuild_at: null,
      last_error: null,
    });
    mocks.search.mockReset().mockResolvedValue({ citations: [] });
    mocks.rebuild.mockReset().mockResolvedValue({ document_count: 3 });
  });

  afterEach(cleanup);

  it("does not repeat KB status when an Activity pane resumes", async () => {
    const queryClient = new QueryClient();
    const view = render(pageTree(queryClient));
    await waitFor(() => expect(mocks.status).toHaveBeenCalledTimes(1));

    await act(async () => {
      view.rerender(pageTree(queryClient, "hidden"));
    });
    await act(async () => {
      view.rerender(pageTree(queryClient, "visible"));
      await new Promise((resolve) => setTimeout(resolve, 1000));
    });

    expect(mocks.status).toHaveBeenCalledTimes(1);
  });

  it("lists indexed documents before the operator enters a query", async () => {
    mocks.search.mockResolvedValue({
      citations: [
        {
          path: "docs/kb/faq-public.md",
          version: "0123456789abcdef",
          snippet: "Customer-facing refund guidance.",
          audience: "public",
        },
      ],
    });

    render(pageTree());

    await waitFor(() =>
      expect(mocks.search).toHaveBeenCalledWith({
        q: "",
        audience: "operator",
        limit: 20,
      }),
    );
    expect(await screen.findByText("docs/kb/faq-public.md")).toBeTruthy();
  });

  it("refetches the current search and keys a different audience separately", async () => {
    render(pageTree());
    await waitFor(() => expect(mocks.status).toHaveBeenCalledTimes(1));
    await waitFor(() =>
      expect(mocks.search).toHaveBeenCalledWith({
        q: "",
        audience: "operator",
        limit: 20,
      }),
    );

    const input = screen.getByPlaceholderText(i18n.t("kb.queryPlaceholder"));
    fireEvent.change(input, { target: { value: "pricing" } });
    fireEvent.click(screen.getByText(i18n.t("kb.search")).closest("button")!);
    await waitFor(() =>
      expect(mocks.search).toHaveBeenCalledWith({
        q: "pricing",
        audience: "operator",
        limit: 20,
      }),
    );
    await waitFor(() =>
      expect(
        screen.getByText(i18n.t("kb.search")).closest("button")?.className,
      ).not.toContain("ant-btn-loading"),
    );

    fireEvent.click(screen.getByText(i18n.t("kb.search")).closest("button")!);
    await waitFor(() => expect(mocks.search).toHaveBeenCalledTimes(3));

    const audience = document.querySelector(".ant-select") as HTMLElement;
    fireEvent.mouseDown(audience);
    fireEvent.click(await screen.findByText(i18n.t("kb.audienceCustomer")));
    fireEvent.click(screen.getByText(i18n.t("kb.search")).closest("button")!);
    await waitFor(() =>
      expect(mocks.search).toHaveBeenLastCalledWith({
        q: "pricing",
        audience: "customer",
        limit: 20,
      }),
    );
  });
});
