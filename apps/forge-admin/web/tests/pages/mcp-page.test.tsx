import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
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
import { McpPage } from "../../src/admin/modules/mcp/McpPage";
import i18n from "../../src/i18n";

const mocks = vi.hoisted(() => ({
  tools: vi.fn(),
  audit: vi.fn(),
}));

vi.mock("@/runtime/forge-client", () => ({
  adminApi: {
    mcp: {
      tools: mocks.tools,
      audit: mocks.audit,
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
              <McpPage />
            </Activity>
          </App>
        </ConfigProvider>
      </I18nextProvider>
    </QueryClientProvider>
  );
}

describe("McpPage", () => {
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
    mocks.tools.mockReset().mockResolvedValue({
      allowlist: ["users.list"],
      tools: [{ name: "users.list", description: "List users" }],
    });
    mocks.audit.mockReset().mockResolvedValue({ data: [] });
  });

  afterEach(cleanup);

  it("does not repeat MCP reads when an Activity pane resumes", async () => {
    const queryClient = new QueryClient();
    const view = render(pageTree(queryClient));
    await waitFor(() => expect(mocks.audit).toHaveBeenCalledTimes(1));

    view.rerender(pageTree(queryClient, "hidden"));
    view.rerender(pageTree(queryClient, "visible"));

    await new Promise((resolve) => setTimeout(resolve, 100));
    expect(mocks.tools).toHaveBeenCalledTimes(1);
    expect(mocks.audit).toHaveBeenCalledTimes(1);
  });

  it("reloads both MCP resources from the refresh button", async () => {
    render(pageTree());
    await waitFor(() => expect(mocks.audit).toHaveBeenCalledTimes(1));
    await waitFor(() =>
      expect(document.querySelector(".ant-btn-loading")).toBeNull(),
    );

    fireEvent.click(
      screen.getByText(i18n.t("mcp.refresh")).closest("button")!,
    );

    await waitFor(() => {
      expect(mocks.tools).toHaveBeenCalledTimes(2);
      expect(mocks.audit).toHaveBeenCalledTimes(2);
    });
  });
});
