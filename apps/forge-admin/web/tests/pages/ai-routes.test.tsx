import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { App, ConfigProvider } from "antd";
import { I18nextProvider } from "react-i18next";
import { MemoryRouter } from "react-router";
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "@/core/i18n";
import RoutesPage from "../../src/modules/infra/ai/routes/page";
import { RouteResolvePreview } from "../../src/modules/infra/ai/RouteResolvePreview";
import {
  classifyResolveFailure,
  deploymentsForOperation,
  nextRouteKey,
  parseRouteKey,
  pruneTargetsForOperation,
  validateRouteTargets,
} from "../../src/modules/infra/ai/routeKey";
import { adminQueryKeys } from "@/core/query/keys";

const api = vi.hoisted(() => ({
  listRoutes: vi.fn(),
  upsertRoute: vi.fn(),
  listModels: vi.fn(),
  listBudgetPolicies: vi.fn(),
  listPrompts: vi.fn(),
  listRateLimitPolicies: vi.fn(),
  upsertBudgetPolicy: vi.fn(),
  resolveRoute: vi.fn(),
}));

vi.mock("@/modules/infra/ai/api", () => ({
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
            <MemoryRouter>
              <App>{ui}</App>
            </MemoryRouter>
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

  it("generates dotted RouteKeys from display names", () => {
    expect(nextRouteKey("Support reply", new Set())).toBe("platform.support_reply");
    expect(nextRouteKey("Support reply", new Set(["platform.support_reply"]))).toBe(
      "platform.support_reply_2",
    );
    expect(parseRouteKey(nextRouteKey("Support reply", new Set())).ok).toBe(true);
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

  it("filters deployments by route operation and keeps selected mismatches", () => {
    const models = [
      { id: "chat1", operation: "chat", alias: "Chat" },
      { id: "emb1", operation: "embedding", alias: "Emb" },
      { id: "chat2", operation: "chat", alias: "Chat 2" },
    ];
    expect(deploymentsForOperation(models, "chat").map((m) => m.id)).toEqual([
      "chat1",
      "chat2",
    ]);
    expect(
      deploymentsForOperation(models, "chat", ["emb1"]).map((m) => m.id),
    ).toEqual(["chat1", "chat2", "emb1"]);
    expect(
      pruneTargetsForOperation(
        [
          { deployment_id: "chat1", enabled: true },
          { deployment_id: "emb1", enabled: true },
          { deployment_id: "", enabled: true },
        ],
        models,
        "chat",
      ),
    ).toEqual([
      { deployment_id: "chat1", enabled: true },
      { deployment_id: "", enabled: true },
    ]);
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
    30_000,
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
          display_name: "Support reply",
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
        {
          id: "m2",
          alias: "embed",
          connection_id: "c1",
          upstream_model: "e",
          operation: "embedding",
          enabled: true,
        },
      ],
    });
    api.listBudgetPolicies.mockResolvedValue({ items: [] });
    api.listPrompts.mockResolvedValue({
      items: [
        {
          key: "support.system",
          display_name: "Support system",
          versions: [],
        },
      ],
    });
    api.listRateLimitPolicies.mockResolvedValue({
      items: [{ id: "openai_rate", version: 1 }],
    });
    api.upsertBudgetPolicy.mockResolvedValue({ item: { id: "b1" } });
    api.upsertRoute.mockResolvedValue({ item: {} });
  });

  afterEach(() => {
    cleanup();
  });

  it(
    "saves a route and invalidates route queries",
    async () => {
      const { client } = wrap(<RoutesPage />);
      const spy = vi.spyOn(client, "invalidateQueries");
      await screen.findByText("Support reply");

      fireEvent.click(screen.getByRole("button", { name: /^Edit$/i }));
      await screen.findByTestId("route-key");
      fireEvent.click(screen.getByRole("button", { name: /^Save$/i }));

      await waitFor(() => expect(api.upsertRoute).toHaveBeenCalled());
      expect(api.upsertBudgetPolicy).not.toHaveBeenCalled();
      const routeBody = api.upsertRoute.mock.calls.at(-1)?.[0] as {
        key: string;
        display_name: string;
        budget_policy_id?: string | null;
      };
      expect(routeBody.key).toBe("support.reply");
      expect(routeBody.display_name).toBe("Support reply");
      expect(routeBody.budget_policy_id ?? null).toBeNull();
      expect("owner" in routeBody).toBe(false);
      await waitFor(() => {
        expect(spy).toHaveBeenCalledWith({
          queryKey: adminQueryKeys.ai.routes(),
        });
      });
    },
    30_000,
  );

  it(
    "persists route-level temperature and max output tokens",
    async () => {
      wrap(<RoutesPage />);
      await screen.findByText("Support reply");
      fireEvent.click(screen.getByRole("button", { name: /^Edit$/i }));
      await screen.findByTestId("param-temperature");
      // Chat routes must expose thinking as a visible override control.
      expect(screen.getByTestId("param-thinking")).toBeTruthy();
      expect(screen.getByText("Thinking")).toBeTruthy();
      fireEvent.change(screen.getByTestId("param-temperature"), {
        target: { value: "0.2" },
      });
      fireEvent.change(screen.getByTestId("param-max-output-tokens"), {
        target: { value: "1024" },
      });
      fireEvent.click(screen.getByRole("button", { name: /^Save$/i }));
      await waitFor(() => expect(api.upsertRoute).toHaveBeenCalled());
      const body = api.upsertRoute.mock.calls.at(-1)?.[0] as {
        params?: {
          temperature?: number;
          max_output_tokens?: number;
        };
      };
      expect(body.params?.temperature).toBe(0.2);
      expect(body.params?.max_output_tokens).toBe(1024);
    },
    30_000,
  );
});
