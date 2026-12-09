import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { App, ConfigProvider } from "antd";
import { I18nextProvider } from "react-i18next";
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "../../src/i18n";
import { RoutesPage } from "../../src/admin/modules/ai/RoutesPage";
import { RouteResolvePreview } from "../../src/admin/modules/ai/RouteResolvePreview";
import {
  classifyResolveFailure,
  parseRouteKey,
  validateRouteTargets,
} from "../../src/admin/modules/ai/routeKey";
import { adminQueryKeys } from "../../src/admin/query/keys";

const api = vi.hoisted(() => ({
  listRoutes: vi.fn(),
  upsertRoute: vi.fn(),
  listModels: vi.fn(),
  listBudgetPolicies: vi.fn(),
  upsertBudgetPolicy: vi.fn(),
  resolveRoute: vi.fn(),
}));

vi.mock("@/admin/modules/ai/api", () => ({
  aiAdminApi: api,
}));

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

describe("AI route helpers", () => {
  it("rejects invalid RouteKey client-side", () => {
    expect(parseRouteKey("").ok).toBe(false);
    expect(parseRouteKey("Support.reply").ok).toBe(false);
    expect(parseRouteKey("support..reply").ok).toBe(false);
    expect(parseRouteKey("single").ok).toBe(false);
    expect(parseRouteKey("support.reply")).toEqual({ ok: true, key: "support.reply" });
  });

  it("rejects duplicate and all-disabled targets", () => {
    expect(
      validateRouteTargets([
        { deployment_id: "a", enabled: true },
        { deployment_id: "a", enabled: true },
      ]).ok,
    ).toBe(false);
    expect(
      validateRouteTargets([
        { deployment_id: "a", enabled: false },
        { deployment_id: "b", enabled: false },
      ]),
    ).toEqual({ ok: false, reason: "all_disabled" });
    expect(
      validateRouteTargets([{ deployment_id: "a", enabled: true }]),
    ).toEqual({ ok: true });
  });

  it("distinguishes capability failure from credential cooldown", () => {
    expect(classifyResolveFailure("no eligible deployment")).toBe("capability");
    expect(classifyResolveFailure("capability requirements unmet")).toBe("capability");
    expect(classifyResolveFailure("credential cooling until …")).toBe(
      "credential_cooldown",
    );
    expect(classifyResolveFailure("rate limit cooldown")).toBe("credential_cooldown");
  });
});

describe("AI RouteResolvePreview", () => {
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
    api.resolveRoute.mockReset();
  });

  afterEach(() => {
    cleanup();
  });

  it(
    "shows capability vs credential cooldown alerts",
    async () => {
      api.resolveRoute.mockRejectedValueOnce(new Error("no eligible deployment for route"));
      wrap(<RouteResolvePreview routeKey="support.reply" />);
      fireEvent.change(screen.getByTestId("resolve-route-key"), {
        target: { value: "support.reply" },
      });
      fireEvent.click(screen.getByRole("button", { name: /^Resolve$/i }));
      await screen.findByTestId("resolve-failure-capability");

      api.resolveRoute.mockRejectedValueOnce(new Error("credential cooling until 2030"));
      fireEvent.click(screen.getByRole("button", { name: /^Resolve$/i }));
      await screen.findByTestId("resolve-failure-credential_cooldown");
    },
    15_000,
  );
});

describe("AI RoutesPage budgets", () => {
  beforeAll(async () => {
    await i18n.changeLanguage("en-US");
  });

  beforeEach(() => {
    for (const fn of Object.values(api)) fn.mockReset();
    api.listRoutes.mockResolvedValue({
      items: [
        {
          key: "support.reply",
          owner: "platform",
          operation: "chat",
          targets: [{ deployment_id: "m1", enabled: true }],
          version: 1,
        },
      ],
    });
    api.listModels.mockResolvedValue({
      items: [
        {
          id: "m1",
          alias: "gpt",
          connection_id: "c1",
          upstream_model: "x",
          operation: "chat",
          enabled: true,
        },
      ],
    });
    api.listBudgetPolicies.mockResolvedValue({ items: [] });
    api.upsertBudgetPolicy.mockResolvedValue({ item: { id: "b1" } });
    api.upsertRoute.mockResolvedValue({ item: {} });
  });

  afterEach(() => {
    cleanup();
  });

  it(
    "invalidates route and budget-policy queries on save with budget",
    async () => {
      const { client } = wrap(<RoutesPage />);
      const spy = vi.spyOn(client, "invalidateQueries");
      await screen.findByText("support.reply");

      fireEvent.click(screen.getByRole("button", { name: /^Edit$/i }));
      await screen.findByTestId("route-key");
      fireEvent.change(screen.getByTestId("budget-id"), { target: { value: "b1" } });
      fireEvent.change(screen.getByTestId("budget-micros"), { target: { value: "1000" } });
      fireEvent.click(screen.getByRole("button", { name: /^Save$/i }));

      await waitFor(() => expect(api.upsertRoute).toHaveBeenCalled());
      expect(api.upsertBudgetPolicy).toHaveBeenCalled();
      await waitFor(() => {
        expect(spy).toHaveBeenCalledWith({
          queryKey: adminQueryKeys.ai.routes(),
        });
        expect(spy).toHaveBeenCalledWith({
          queryKey: adminQueryKeys.ai.budgetPolicies(),
        });
      });
    },
    20_000,
  );
});
