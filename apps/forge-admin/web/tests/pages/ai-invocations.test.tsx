import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { App, ConfigProvider } from "antd";
import { Activity } from "react";
import { I18nextProvider } from "react-i18next";
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "@/core/i18n";
import InvocationsPage from "../../src/modules/infra/ai/invocations/page";
import UsagePage from "../../src/modules/infra/ai/usage/page";
import { adminQueryKeys } from "@/core/query/keys";
import type { AiInvocationView } from "../../src/modules/infra/ai/types";

const api = vi.hoisted(() => ({
  listInvocations: vi.fn(),
  listUsage: vi.fn(),
  listRoutes: vi.fn(),
  listModels: vi.fn(),
  listConnections: vi.fn(),
}));

vi.mock("@/modules/infra/ai/api", () => ({
  aiAdminApi: api,
}));

const sample: AiInvocationView = {
  id: "inv_1",
  request_id: "req_1",
  route: "support.reply",
  tenant_id: "t1",
  operation: "chat",
  deployment_id: "gpt4",
  status: "ok",
  outcome_unknown: true,
  control_plane_version: 9,
  route_version: 2,
  admission_decision: "allow",
  rate_delayed_ms: 42,
  created_at: "2026-12-01T10:00:00Z",
  created_at_unix_ms: 1_764_583_200_000,
  finished_at_unix_ms: 1_764_583_200_120,
  cost_micros: 100,
  finish_reason: "stop",
  error_code: null,
  prompt_snapshot: {
    key: "support.system",
    version: "v1",
    content_hash: "abc123",
  },
  usage: {
    input_tokens: 10,
    output_tokens: 5,
    media_units: 0,
    cost_micros: 100,
  },
  attempts: [
    {
      index: 0,
      deployment_id: "gpt4",
      credential_id: "cred_1",
      admission_scope: "global",
      admission_decision: "allow",
      rate_delayed_ms: 0,
      status: "ok",
      error_code: "AI_PROVIDER_TIMEOUT",
      latency_ms: 120,
      outcome_unknown: false,
    },
  ],
};

async function selectOption(testId: string, label: RegExp | string) {
  const selector = screen.getByTestId(testId);
  const root = selector.closest(".ant-select") ?? selector;
  fireEvent.mouseDown(root.querySelector("input") ?? root);
  const option = await waitFor(() => {
    const items = Array.from(
      document.querySelectorAll(
        ".ant-select-dropdown:not(.ant-select-dropdown-hidden) .ant-select-item-option-content",
      ),
    );
    const match = items.find((el) =>
      typeof label === "string"
        ? el.textContent === label
        : label.test(el.textContent ?? ""),
    );
    expect(match).toBeTruthy();
    return match as HTMLElement;
  });
  fireEvent.click(option);
}

function wrap(ui: React.ReactNode, client = new QueryClient({
  defaultOptions: { queries: { retry: false } },
})) {
  return {
    client,
    ...render(
      <QueryClientProvider client={client}>
        <I18nextProvider i18n={i18n}>
          <ConfigProvider>
            <App>{ui}</App>
          </ConfigProvider>
        </I18nextProvider>
      </QueryClientProvider>,
    ),
  };
}

describe("AI usage helpers", () => {
  it("puts every invocation filter into the query key", () => {
    const a = adminQueryKeys.ai.invocations({
      route: "a",
      status: "ok",
      operation: "chat",
      from: "2026-01-01",
      to: "2026-01-31",
      page: 1,
      pageSize: 20,
    });
    const b = adminQueryKeys.ai.invocations({
      route: "b",
      status: "ok",
      operation: "chat",
      from: "2026-01-01",
      to: "2026-01-31",
      page: 1,
      pageSize: 20,
    });
    expect(a).not.toEqual(b);
  });
});

describe("AI InvocationsPage", () => {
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
    for (const fn of Object.values(api)) fn.mockReset();
    api.listInvocations.mockResolvedValue({ items: [sample], total: 1 });
    api.listUsage.mockResolvedValue({
      items: [
        {
          bucket: "2026-12-01",
          group_by: "day",
          invocations: 10,
          errors: 1,
          input_tokens: 100,
          output_tokens: 50,
          cost_micros: 1000,
          media_units: 0,
        },
      ],
      source: "mixed",
    });
    api.listRoutes.mockResolvedValue({
      items: [
        {
          key: "support.reply",
          display_name: "Support reply",
          operation: "chat",
          targets: [],
          version: 1,
        },
      ],
    });
    api.listModels.mockResolvedValue({
      items: [
        {
          id: "gpt4",
          alias: "GPT-4",
          connection_id: "c1",
          upstream_model: "gpt-4",
          operation: "chat",
          enabled: true,
        },
      ],
    });
    api.listConnections.mockResolvedValue({ items: [] });
  });

  afterEach(() => {
    cleanup();
  });

  it(
    "shows range tabs and summary stats",
    async () => {
      wrap(<InvocationsPage />);
      await screen.findByText("inv_1");
      expect(screen.getByTestId("invocations-range-7d")).toBeTruthy();
      expect(screen.getByTestId("invocations-range-30d")).toBeTruthy();
      await waitFor(() => {
        expect(screen.getByTestId("invocations-stats")).toBeTruthy();
        expect(screen.getAllByText("Error rate").length).toBeGreaterThan(0);
        expect(screen.getAllByText("Avg cost / call").length).toBeGreaterThan(0);
      });
      fireEvent.click(screen.getByTestId("invocations-range-30d"));
      await waitFor(() => {
        const keyText = screen.getByTestId("invocation-filter-key").textContent ?? "";
        expect(keyText).toContain('"from"');
        expect(keyText).toContain('"to"');
      });
      expect(api.listUsage).toHaveBeenCalled();
    },
    30_000,
  );

  it(
    "applies select filters into the query key",
    async () => {
      wrap(<InvocationsPage />);
      await screen.findByText("inv_1");
      expect(screen.getByTestId("outcome-unknown-tag")).toBeTruthy();

      await selectOption("filter-route", /Support reply/);
      await selectOption("filter-status", /^Succeeded$/);
      fireEvent.click(screen.getByRole("button", { name: /^Apply$/i }));

      await waitFor(() => {
        const keyText = screen.getByTestId("invocation-filter-key").textContent ?? "";
        expect(keyText).toContain("support.reply");
        expect(keyText).toContain('"status":"ok"');
      });
      expect(screen.queryByText(/sk-/i)).toBeNull();
    },
    30_000,
  );

  it(
    "shows comprehensive invocation detail",
    async () => {
      wrap(<InvocationsPage />);
      await screen.findByText("inv_1");
      fireEvent.click(screen.getByRole("button", { name: /^View$/i }));
      await screen.findByTestId("detail-admission");
      expect(screen.getByTestId("detail-admission").textContent).toBe("allow");
      expect(screen.getByTestId("detail-rate-delayed").textContent).toBe("42");
      expect(screen.getByTestId("detail-cp-version").textContent).toBe("9");
      expect(screen.getByTestId("attempt-error").textContent).toBe("AI_PROVIDER_TIMEOUT");
      expect(screen.getByText("req_1")).toBeTruthy();
      expect(screen.getByText("support.system")).toBeTruthy();
      expect(screen.getByText("abc123")).toBeTruthy();
      expect(screen.getByText("cred_1")).toBeTruthy();
      expect(screen.queryByText(/provider_headers/i)).toBeNull();
      expect(screen.getByTestId("detail-outcome-unknown")).toBeTruthy();
    },
    30_000,
  );

  it(
    "keeps filter state across Activity restore",
    async () => {
      const client = new QueryClient({
        defaultOptions: { queries: { retry: false } },
      });
      const tree = (mode: "visible" | "hidden") => (
        <QueryClientProvider client={client}>
          <I18nextProvider i18n={i18n}>
            <ConfigProvider>
              <App>
                <Activity mode={mode}>
                  <InvocationsPage />
                </Activity>
              </App>
            </ConfigProvider>
          </I18nextProvider>
        </QueryClientProvider>
      );
      const view = render(tree("visible"));
      await screen.findByText("inv_1");
      await selectOption("filter-route", /Support reply/);
      fireEvent.click(screen.getByRole("button", { name: /^Apply$/i }));
      await waitFor(() => {
        expect(screen.getByTestId("invocation-filter-key").textContent).toContain(
          "support.reply",
        );
      });
      const before = screen.getByTestId("invocation-filter-key").textContent;
      await act(async () => {
        view.rerender(tree("hidden"));
      });
      await act(async () => {
        view.rerender(tree("visible"));
      });
      await screen.findByText("inv_1");
      expect(screen.getByTestId("invocation-filter-key").textContent).toBe(before);
    },
    30_000,
  );
});

describe("AI UsagePage", () => {
  beforeAll(async () => {
    await i18n.changeLanguage("en-US");
  });

  beforeEach(() => {
    for (const fn of Object.values(api)) fn.mockReset();
    api.listInvocations.mockResolvedValue({ items: [sample], total: 1 });
    api.listRoutes.mockResolvedValue({
      items: [
        {
          key: "support.reply",
          display_name: "Support reply",
          operation: "chat",
          targets: [],
          version: 1,
        },
      ],
    });
    api.listModels.mockResolvedValue({ items: [] });
    api.listConnections.mockResolvedValue({ items: [] });
    api.listUsage.mockResolvedValue({
      items: [
        {
          bucket: "2026-12-01",
          group_by: "day",
          invocations: 10,
          errors: 1,
          input_tokens: 100,
          output_tokens: 50,
          cost_micros: 1000,
          media_units: 0,
        },
      ],
      source: "mixed",
    });
  });

  afterEach(() => {
    cleanup();
  });

  it(
    "renders usage stats and chart without secret material",
    async () => {
      wrap(<UsagePage />);
      await waitFor(() => {
        expect(screen.getByText("2026-12-01")).toBeTruthy();
      });
      expect(screen.getAllByText("Error rate").length).toBeGreaterThan(0);
      expect(screen.getAllByText("Avg cost / call").length).toBeGreaterThan(0);
      expect(screen.getAllByText("Total tokens").length).toBeGreaterThan(0);
      await waitFor(() => {
        expect(screen.getAllByText("$0.0010").length).toBeGreaterThan(0);
      });
      const chart = screen.getByTestId("usage-chart");
      expect(chart.dataset.metric).toBe("cost");
      fireEvent.click(screen.getByRole("radio", { name: "Input tokens" }));
      await waitFor(() => expect(chart.dataset.metric).toBe("input"));
      expect(screen.queryByText(/sk-/i)).toBeNull();
      expect(api.listUsage).toHaveBeenCalled();
      expect(screen.getByTestId("usage-filter-route")).toBeTruthy();
    },
    30_000,
  );
});
