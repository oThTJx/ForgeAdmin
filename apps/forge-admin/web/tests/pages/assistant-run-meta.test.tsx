import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, render, screen, waitFor } from "@testing-library/react";
import { ConfigProvider } from "antd";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  AssistantRunMeta,
  formatCostMicros,
  formatTokens,
  RunMeta,
  shouldRefreshRunMeta,
} from "../../src/modules/ops/assistant/RunMeta";
import type { AssistantRunSummary } from "../../src/modules/ops/assistant/types";

const getRun = vi.fn();

vi.mock("@/runtime/forge-client", () => ({
  API_URL: "http://localhost",
  adminApi: {
    assistant: {
      getRun: (...args: unknown[]) => getRun(...args),
    },
  },
}));

afterEach(() => {
  cleanup();
  getRun.mockReset();
});

const labels = {
  statusLabel: "Status",
  modelLabel: "Model",
  routeLabel: "Route",
  promptLabel: "Prompt",
  tokensLabel: "Tokens",
  latencyLabel: "Latency",
  costLabel: "Cost",
  unknownLabel: "—",
};

function summary(
  overrides: Partial<AssistantRunSummary> = {},
): AssistantRunSummary {
  return {
    run_id: "run-1",
    status: "done",
    usage: { input_tokens: 12, output_tokens: 34 },
    model: "gpt-test",
    route: "primary",
    prompt_version: "pv-9",
    latency_ms: 420,
    cost_micros: 1500,
    ...overrides,
  };
}

describe("assistant run meta formatting", () => {
  it("formats tokens from usage", () => {
    expect(formatTokens({ input_tokens: 12, output_tokens: 34 }, "—")).toBe(
      "12 / 34",
    );
    expect(formatTokens(null, "—")).toBe("—");
  });

  it("renders — for null cost and never invents a number", () => {
    expect(formatCostMicros(null, "—")).toBe("—");
    expect(formatCostMicros(1500, "—")).toBe("$0.001500");
  });

  it("only refreshes on terminal run events", () => {
    expect(shouldRefreshRunMeta("text_delta")).toBe(false);
    expect(shouldRefreshRunMeta("tool_result")).toBe(false);
    expect(shouldRefreshRunMeta("run_finished")).toBe(true);
    expect(shouldRefreshRunMeta("run_cancelled")).toBe(true);
    expect(shouldRefreshRunMeta("run_failed")).toBe(true);
  });
});

describe("RunMeta presentational", () => {
  it("renders status, model, route, prompt version, and tokens", () => {
    render(
      <ConfigProvider>
        <RunMeta summary={summary()} {...labels} />
      </ConfigProvider>,
    );
    const row = screen.getByTestId("assistant-run-meta");
    expect(row.textContent).toContain("done");
    expect(row.textContent).toContain("gpt-test");
    expect(row.textContent).toContain("primary");
    expect(row.textContent).toContain("pv-9");
    expect(row.textContent).toContain("12 / 34");
    expect(row.textContent).toContain("420");
    expect(row.textContent).toContain("1500");
  });

  it("renders — when cost_micros is null", () => {
    render(
      <ConfigProvider>
        <RunMeta summary={summary({ cost_micros: null })} {...labels} />
      </ConfigProvider>,
    );
    expect(screen.getByTestId("assistant-run-meta-cost").textContent).toBe("—");
  });

  it("shows running status without terminal latency", () => {
    render(
      <ConfigProvider>
        <RunMeta
          summary={summary({
            status: "running",
            latency_ms: null,
            cost_micros: null,
          })}
          {...labels}
        />
      </ConfigProvider>,
    );
    const row = screen.getByTestId("assistant-run-meta");
    expect(row.textContent).toContain("running");
    expect(screen.getByTestId("assistant-run-meta-latency").textContent).toBe(
      "—",
    );
  });
});

describe("AssistantRunMeta query", () => {
  it("fetches once for a run id and does not refetch on deltas", async () => {
    getRun.mockResolvedValue(
      summary({ status: "running", latency_ms: null, cost_micros: null }),
    );
    const queryClient = new QueryClient({
      defaultOptions: { queries: { retry: false } },
    });
    const { rerender } = render(
      <QueryClientProvider client={queryClient}>
        <ConfigProvider>
          <AssistantRunMeta runId="run-1" deltaTick={0} {...labels} />
        </ConfigProvider>
      </QueryClientProvider>,
    );
    await waitFor(() => {
      expect(screen.getByTestId("assistant-run-meta").textContent).toContain(
        "running",
      );
    });
    expect(getRun).toHaveBeenCalledTimes(1);
    expect(getRun).toHaveBeenCalledWith("run-1");

    rerender(
      <QueryClientProvider client={queryClient}>
        <ConfigProvider>
          <AssistantRunMeta runId="run-1" deltaTick={1} {...labels} />
        </ConfigProvider>
      </QueryClientProvider>,
    );
    rerender(
      <QueryClientProvider client={queryClient}>
        <ConfigProvider>
          <AssistantRunMeta runId="run-1" deltaTick={2} {...labels} />
        </ConfigProvider>
      </QueryClientProvider>,
    );
    await waitFor(() => {
      expect(getRun).toHaveBeenCalledTimes(1);
    });
  });

  it("does not fetch when runId is empty", () => {
    const queryClient = new QueryClient({
      defaultOptions: { queries: { retry: false } },
    });
    const { container } = render(
      <QueryClientProvider client={queryClient}>
        <ConfigProvider>
          <AssistantRunMeta runId={null} deltaTick={0} {...labels} />
        </ConfigProvider>
      </QueryClientProvider>,
    );
    expect(getRun).not.toHaveBeenCalled();
    expect(container.querySelector('[data-testid="assistant-run-meta"]')).toBeNull();
  });
});
