import { cleanup, render, screen, waitFor } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { App, ConfigProvider } from "antd";
import { I18nextProvider } from "react-i18next";
import { MemoryRouter } from "react-router";
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "../../src/i18n";
import { OverviewPage } from "../../src/admin/modules/ai/OverviewPage";

const overview = vi.hoisted(() => vi.fn());

vi.mock("@/admin/modules/ai/api", () => ({
  aiAdminApi: {
    overview: () => overview(),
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
    });
    renderPage();
    await waitFor(() => {
      expect(screen.getByText(/Not configured yet/i)).toBeTruthy();
    });
    expect(screen.queryByText(/sk-/i)).toBeNull();
    expect(screen.queryByText(/api_key/i)).toBeNull();
  });

  it("shows configured counts from overview", async () => {
    overview.mockResolvedValue({
      control_plane_version: 3,
      connections: 2,
      credentials: 1,
      deployments: 4,
      routes: 5,
      prompts: 1,
      rate_limit_policies: 1,
      budget_policies: 1,
    });
    renderPage();
    await waitFor(() => {
      expect(screen.getByText(/Gateway configured/i)).toBeTruthy();
    });
    expect(screen.getByTestId("ai-overview-status")).toBeTruthy();
    expect(screen.getByTestId("ai-overview-chain")).toBeTruthy();
    expect(screen.getAllByText(/version 3/i).length).toBeGreaterThan(0);
    expect(screen.getByText("2")).toBeTruthy();
    expect(screen.getByText("4")).toBeTruthy();
    expect(screen.queryByText(/sk-secret/i)).toBeNull();
  });
});
