import { cleanup, render, screen, waitFor } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { App, ConfigProvider } from "antd";
import { I18nextProvider } from "react-i18next";
import { MemoryRouter } from "react-router";
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "@/core/i18n";
import OverviewPage from "../../src/modules/infra/ai/overview/page";

const overview = vi.hoisted(() => vi.fn());
const listInvocations = vi.hoisted(() => vi.fn());

vi.mock("@/modules/infra/ai/api", () => ({
  aiAdminApi: {
    overview: () => overview(),
    listInvocations: (...args: unknown[]) => listInvocations(...args),
  },
}));

function renderPage() {
  return render(
    <QueryClientProvider client={new QueryClient()}>
      <I18nextProvider i18n={i18n}>
        <ConfigProvider>
          <App>
            <MemoryRouter>
              <OverviewPage />
            </MemoryRouter>
          </App>
        </ConfigProvider>
      </I18nextProvider>
    </QueryClientProvider>,
  );
}

describe("AI OverviewPage", () => {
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
    overview.mockReset();
    listInvocations.mockReset();
    listInvocations.mockResolvedValue({ items: [], total: 0, page: 1, pageSize: 10 });
  });

  afterEach(() => {
    cleanup();
  });

  it("shows unconfigured state without secret material", async () => {
    overview.mockResolvedValue({
      control_plane_version: 0,
      connections: 0,
      credentials: 0,
      deployments: 0,
      routes: 0,
      prompts: 0,
      rate_limit_policies: 0,
      budget_policies: 0,
      effective_routes: [],
      effective_ready: 0,
      effective_blocked: 0,
    });
    renderPage();
    await waitFor(() => {
      expect(screen.getByText(/Not configured yet/i)).toBeTruthy();
    });
    expect(screen.getByTestId("ai-overview-chain")).toBeTruthy();
    expect(screen.queryByTestId("ai-overview-cost")).toBeNull();
    expect(screen.queryByText(/sk-/i)).toBeNull();
  });

  it("shows cost snapshot and ops sections when configured", async () => {
    overview.mockResolvedValue({
      control_plane_version: 3,
      connections: 2,
      credentials: 1,
      deployments: 4,
      routes: 5,
      prompts: 1,
      rate_limit_policies: 1,
      budget_policies: 1,
      effective_ready: 1,
      effective_blocked: 1,
      effective_routes: [
        {
          route: "assistant.operator.chat",
          operation: "chat",
          status: "ready",
          configured_targets: [
            {
              deployment_id: "d1",
              target_enabled: true,
              alias: "chat",
              connection_id: "c1",
              conformance: "passed",
              deployment_present: true,
              deployment_enabled: true,
            },
          ],
          eligible: [
            {
              deployment_id: "d1",
              alias: "chat",
              connection_id: "c1",
              upstream_model: "gpt",
              conformance: "passed",
              enabled: true,
            },
          ],
          route_version: 1,
        },
        {
          route: "kb.embed",
          operation: "embedding",
          status: "blocked",
          gap: "no_eligible",
          configured_targets: [
            {
              deployment_id: "d2",
              target_enabled: true,
              alias: "embed",
              connection_id: "c1",
              conformance: "failed",
              deployment_present: true,
              deployment_enabled: true,
              excluded_reason: "conformance",
            },
          ],
          eligible: [],
          route_version: 1,
        },
      ],
      cost_windows: {
        today: {
          from_day: "2026-12-13",
          to_day: "2026-12-13",
          source: "invocation",
          invocations: 2,
          errors: 0,
          error_bps: 0,
          cost_micros: 49,
          input_tokens: 11,
          output_tokens: 6,
          media_units: 0,
        },
        d7: {
          from_day: "2026-12-07",
          to_day: "2026-12-13",
          source: "invocation",
          invocations: 10,
          errors: 1,
          error_bps: 1000,
          cost_micros: 5000,
          input_tokens: 100,
          output_tokens: 40,
          media_units: 0,
        },
        d30: {
          from_day: "2026-11-14",
          to_day: "2026-12-13",
          source: "invocation",
          invocations: 291,
          errors: 2,
          error_bps: 68,
          cost_micros: 148600,
          input_tokens: 1000,
          output_tokens: 400,
          media_units: 0,
        },
        mtd: {
          from_day: "2026-12-01",
          to_day: "2026-12-13",
          source: "invocation",
          invocations: 0,
          errors: 0,
          error_bps: 0,
          cost_micros: 0,
          input_tokens: 0,
          output_tokens: 0,
          media_units: 0,
        },
      },
      budget_windows: [
        {
          policy_id: "tenant_default",
          label: "tenant_default",
          budget_micros: 5_000_000,
          spent_micros: 0,
          reserved_micros: 0,
          remaining_micros: 5_000_000,
          used_bps: 0,
          alert_threshold_bps: 8000,
          alert_hit: false,
        },
      ],
    });
    listInvocations.mockResolvedValue({
      items: [
        {
          id: "inv-1",
          request_id: "req-1",
          route: "platform.chat",
          operation: "chat",
          status: "succeeded",
          control_plane_version: 3,
          route_version: 1,
          created_at: "2026-12-13T03:00:00.000Z",
          created_at_unix_ms: 1_766_000_000_000,
          cost_micros: 49,
          outcome_unknown: false,
          attempts: [],
          usage: {
            input_tokens: 11,
            output_tokens: 6,
            media_units: 0,
            cost_micros: 49,
          },
        },
      ],
      total: 1,
      page: 1,
      pageSize: 10,
    });
    renderPage();
    await waitFor(() => {
      expect(screen.getByText(/Gateway is live/i)).toBeTruthy();
    });
    expect(screen.getByTestId("ai-overview-cost")).toBeTruthy();
    expect(screen.getByTestId("ai-overview-ops-strip")).toBeTruthy();
    expect(screen.getByTestId("ai-overview-budget")).toBeTruthy();
    expect(screen.getByText(/Cost snapshot/i)).toBeTruthy();
    expect(screen.getByText(/291 calls · err 2/i)).toBeTruthy();
    expect(screen.getByText("kb.embed")).toBeTruthy();
    expect(screen.getByText("platform.chat")).toBeTruthy();
    expect(screen.getByTestId("ai-overview-primary-cta").textContent).toMatch(
      /Open routes/i,
    );
  });

  it("points primary CTA at the first missing stage", async () => {
    overview.mockResolvedValue({
      control_plane_version: 1,
      connections: 1,
      credentials: 1,
      deployments: 0,
      routes: 0,
      prompts: 0,
      rate_limit_policies: 0,
      budget_policies: 0,
      effective_routes: [],
      effective_ready: 0,
      effective_blocked: 0,
    });
    renderPage();
    await waitFor(() => {
      expect(screen.getByTestId("ai-overview-primary-cta").textContent).toMatch(
        /Add model/i,
      );
    });
  });
});
