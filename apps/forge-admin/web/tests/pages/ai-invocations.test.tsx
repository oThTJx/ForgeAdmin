import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { App, ConfigProvider } from "antd";
import { Activity } from "react";
import { I18nextProvider } from "react-i18next";
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "../../src/i18n";
import { InvocationsPage } from "../../src/admin/modules/ai/InvocationsPage";
import { UsagePage } from "../../src/admin/modules/ai/UsagePage";
import {
  aggregateUsageFromInvocations,
  containsSecretMaterial,
} from "../../src/admin/modules/ai/usageAggregate";
import { adminQueryKeys } from "../../src/admin/query/keys";
import type { AiInvocationView } from "../../src/admin/modules/ai/types";

const api = vi.hoisted(() => ({
  listInvocations: vi.fn(),
  listUsage: vi.fn(),
}));

vi.mock("@/admin/modules/ai/api", () => ({
  aiAdminApi: api,
}));

const sample: AiInvocationView = {
  id: "inv_1",
  route: "support.reply",
  tenant_id: "t1",
  operation: "chat",
  provider: "openai",
  deployment_id: "gpt4",
  status: "ok",
  outcome_unknown: true,
  control_plane_version: 9,
  admission_decision: "allow",
  rate_delayed_ms: 42,
  created_at: "2026-12-01T10:00:00Z",
  usage: { input_tokens: 10, output_tokens: 5, cost_micros: 100 },
  attempts: [
    {
      index: 0,
      deployment_id: "gpt4",
      provider: "openai",
      status: "ok",
      latency_ms: 120,
      error_message: "redacted timeout",
    },
  ],
};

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
      tenant_id: "t",
      operation: "chat",
      provider: "openai",
      deployment_id: "m1",
      status: "ok",
      outcome_unknown: true,
      from: "2026-01-01",
      to: "2026-01-31",
      limit: 20,
      offset: 0,
      sort: "created_at_desc",
    });
    const b = adminQueryKeys.ai.invocations({
      route: "b",
      tenant_id: "t",
      operation: "chat",
      provider: "openai",
      deployment_id: "m1",
      status: "ok",
      outcome_unknown: true,
      from: "2026-01-01",
      to: "2026-01-31",
      limit: 20,
      offset: 0,
      sort: "created_at_desc",
    });
    expect(a).not.toEqual(b);
  });

  it("does not double-count attempt usage when aggregating", () => {
    const withAttemptNoise = {
      ...sample,
      attempts: [
        {
          index: 0,
          deployment_id: "gpt4",
          status: "ok",
          usage: { input_tokens: 999, cost_micros: 9999 },
        },
      ],
    } as unknown as AiInvocationView;
    const buckets = aggregateUsageFromInvocations([withAttemptNoise], "route");
    expect(buckets[0].input_tokens).toBe(10);
    expect(buckets[0].cost_micros).toBe(100);
  });

  it("detects secret-like material", () => {
    expect(containsSecretMaterial({ api_key: "sk-secret" })).toBe(true);
    expect(containsSecretMaterial({ provider_headers: { a: 1 } })).toBe(true);
    expect(containsSecretMaterial(sample)).toBe(false);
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
    api.listInvocations.mockReset();
    api.listUsage.mockReset();
    api.listInvocations.mockResolvedValue({ items: [sample], total: 1 });
    api.listUsage.mockResolvedValue({ items: [] });
  });

  afterEach(() => {
    cleanup();
  });

  it(
    "applies filters into the query key and marks outcome unknown",
    async () => {
      wrap(<InvocationsPage />);
      await screen.findByText("inv_1");
      expect(screen.getByTestId("outcome-unknown-tag")).toBeTruthy();

      fireEvent.change(screen.getByTestId("filter-route"), {
        target: { value: "support.reply" },
      });
      fireEvent.change(screen.getByTestId("filter-tenant"), {
        target: { value: "t1" },
      });
      fireEvent.change(screen.getByTestId("filter-operation"), {
        target: { value: "chat" },
      });
      fireEvent.change(screen.getByTestId("filter-provider"), {
        target: { value: "openai" },
      });
      fireEvent.change(screen.getByTestId("filter-deployment"), {
        target: { value: "gpt4" },
      });
      fireEvent.change(screen.getByTestId("filter-status"), {
        target: { value: "ok" },
      });
      fireEvent.change(screen.getByTestId("filter-from"), {
        target: { value: "2026-12-01" },
      });
      fireEvent.change(screen.getByTestId("filter-to"), {
        target: { value: "2026-12-09" },
      });
      fireEvent.click(screen.getByTestId("filter-outcome-unknown"));
      fireEvent.click(screen.getByRole("button", { name: /^Apply$/i }));

      await waitFor(() => {
        const keyText = screen.getByTestId("invocation-filter-key").textContent ?? "";
        expect(keyText).toContain("support.reply");
        expect(keyText).toContain("t1");
        expect(keyText).toContain("openai");
        expect(keyText).toContain("outcome_unknown");
      });
      expect(screen.queryByText(/sk-/i)).toBeNull();
    },
    30_000,
  );

  it(
    "shows admission and rate-delayed detail without provider headers",
    async () => {
      wrap(<InvocationsPage />);
      await screen.findByText("inv_1");
      fireEvent.click(screen.getByRole("button", { name: /^Open$/i }));
      await screen.findByTestId("detail-admission");
      expect(screen.getByTestId("detail-admission").textContent).toBe("allow");
      expect(screen.getByTestId("detail-rate-delayed").textContent).toBe("42");
      expect(screen.getByTestId("detail-cp-version").textContent).toBe("9");
      expect(screen.getByTestId("attempt-error").textContent).toBe("redacted timeout");
      expect(screen.queryByText(/provider_headers/i)).toBeNull();
      expect(screen.getByTestId("detail-outcome-unknown")).toBeTruthy();
    },
    30_000,
  );

  it(
    "keeps pagination/sort filter state across Activity restore",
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
      fireEvent.change(screen.getByTestId("filter-route"), {
        target: { value: "support.reply" },
      });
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
    api.listInvocations.mockReset().mockResolvedValue({ items: [sample], total: 1 });
    api.listUsage.mockReset().mockResolvedValue({
      items: [
        {
          bucket: "2026-12-01",
          day: "2026-12-01",
          group_by: "day",
          invocations: 1,
          input_tokens: 10,
          output_tokens: 5,
          cost_micros: 100,
        },
      ],
    });
  });

  afterEach(() => {
    cleanup();
  });

  it(
    "renders server usage buckets without secret material",
    async () => {
      wrap(<UsagePage />);
      await waitFor(() => {
        expect(screen.getByText("2026-12-01")).toBeTruthy();
      });
      await waitFor(() => {
        expect(screen.getAllByText("$0.0001").length).toBeGreaterThan(0);
      });
      const chart = screen.getByTestId("usage-chart");
      expect(chart.dataset.metric).toBe("cost");
      fireEvent.click(screen.getByRole("radio", { name: "Input tokens" }));
      await waitFor(() => expect(chart.dataset.metric).toBe("input"));
      expect(screen.queryByText(/sk-/i)).toBeNull();
      expect(api.listUsage).toHaveBeenCalled();
    },
    30_000,
  );
});
