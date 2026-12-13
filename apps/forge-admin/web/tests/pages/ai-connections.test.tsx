import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { App, ConfigProvider } from "antd";
import { I18nextProvider } from "react-i18next";
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "@/core/i18n";
import ConnectionsPage from "../../src/modules/infra/ai/connections/page";
import { CredentialPool } from "../../src/modules/infra/ai/CredentialPool";
import { adminQueryKeys } from "@/core/query/keys";

const api = vi.hoisted(() => ({
  listConnections: vi.fn(),
  upsertConnection: vi.fn(),
  testConnection: vi.fn(),
  listCredentials: vi.fn(),
  upsertCredential: vi.fn(),
  deleteCredential: vi.fn(),
  listRateLimitPolicies: vi.fn(),
  upsertRateLimitPolicy: vi.fn(),
}));

vi.mock("@/modules/infra/ai/api", () => ({
  aiAdminApi: api,
}));

function installMatchMedia() {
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

describe("AI CredentialPool", () => {
  beforeAll(async () => {
    installMatchMedia();
    const getComputedStyle = window.getComputedStyle.bind(window);
    vi.spyOn(window, "getComputedStyle").mockImplementation((element) =>
      getComputedStyle(element),
    );
    await i18n.changeLanguage("en-US");
  });

  beforeEach(() => {
    for (const fn of Object.values(api)) fn.mockReset();
    api.listCredentials.mockResolvedValue({
      items: [
        {
          id: "cred_1",
          connection_id: "openai",
          label: "primary",
          priority: 10,
          weight: 1,
          enabled: true,
          secret_present: true,
          health: "cooling",
          cooling_until_unix_ms: 1_893_456_000_000,
          last_rate_limit_reason: "rpm",
        },
      ],
    });
    api.upsertCredential.mockImplementation(
      async (_cid: string, body: Record<string, unknown>) => ({
        item: {
          id: String(body.id ?? "cred_new"),
          connection_id: "openai",
          label: String(body.label ?? "x"),
          priority: 10,
          weight: 1,
          enabled: true,
          secret_present: true,
          health: "healthy",
        },
      }),
    );
  });

  afterEach(() => {
    cleanup();
  });

  it(
    "never renders secret values after save and keeps rotate blank",
    async () => {
      const { client } = wrap(
        <CredentialPool
          connectionId="openai"
          rateLimitDefaults={{
            requests_per_minute: 60,
            tokens_per_minute: 100_000,
            max_concurrency: 8,
          }}
          rateLimitOverride={{
            requests_per_minute: 30,
            tokens_per_minute: null,
            max_concurrency: 2,
          }}
        />,
      );

      await screen.findByText("primary");
      expect(screen.queryByText(/sk-/i)).toBeNull();
      expect(screen.getByTestId("health-cred_1").textContent).toMatch(/Cooling until/);
      expect(screen.getByTestId("rate-limit-defaults").textContent).toMatch(/rpm=60/);
      expect(screen.getByTestId("rate-limit-overrides").textContent).toMatch(/rpm=30/);

      fireEvent.click(screen.getByRole("button", { name: /Rotate secret/i }));
      const modal = await screen.findByRole("dialog");
      const secretInput = within(modal).getByPlaceholderText(/Leave blank to keep/i);
      expect((secretInput as HTMLInputElement).value).toBe("");
      fireEvent.change(secretInput, { target: { value: "sk-new-secret-value" } });
      fireEvent.click(within(modal).getByRole("button", { name: /^Save$/i }));

      await waitFor(() => expect(api.upsertCredential).toHaveBeenCalled());
      expect(api.upsertCredential.mock.calls[0][1].secret).toBe("sk-new-secret-value");
      expect(screen.queryByText("sk-new-secret-value")).toBeNull();
      expect(client.getQueryState(adminQueryKeys.ai.credentials("openai"))).toBeTruthy();
    },
    30_000,
  );

  it(
    "rejects duplicate credential labels",
    async () => {
      wrap(<CredentialPool connectionId="openai" />);
      await screen.findByText("primary");

      fireEvent.click(screen.getByRole("button", { name: /Add credential/i }));
      const modal = await screen.findByRole("dialog");
      fireEvent.change(within(modal).getByLabelText(/^Label$/i), {
        target: { value: "primary" },
      });
      fireEvent.change(within(modal).getByLabelText(/^Secret$/i), {
        target: { value: "sk-other" },
      });
      fireEvent.click(within(modal).getByRole("button", { name: /^Save$/i }));

      await waitFor(() => {
        expect(
          screen.getByText(/Credential label already exists on this connection/i),
        ).toBeTruthy();
      });
      expect(api.upsertCredential).not.toHaveBeenCalled();
    },
    30_000,
  );
});

describe("AI ConnectionsPage policies", () => {
  beforeAll(async () => {
    installMatchMedia();
    await i18n.changeLanguage("en-US");
  });

  beforeEach(() => {
    for (const fn of Object.values(api)) fn.mockReset();
    api.listConnections.mockResolvedValue({
      items: [
        {
          id: "openai",
          preset_id: "openai",
          display_name: "OpenAI Prod",
          base_url: "https://api.openai.com/v1",
          enabled: true,
        },
      ],
    });
    api.listRateLimitPolicies.mockResolvedValue({
      items: [
        {
          id: "openai_rate",
          version: 1,
          requests_per_minute: 30,
          tokens_per_minute: null,
          max_concurrency: 2,
        },
      ],
    });
    api.listCredentials.mockResolvedValue({ items: [] });
    api.upsertRateLimitPolicy.mockResolvedValue({ item: { id: "openai_rate" } });
  });

  afterEach(() => {
    cleanup();
  });

  it(
    "invalidates connection and policy queries when saving rate-limit policy",
    async () => {
      const { client } = wrap(<ConnectionsPage />);
      const spy = vi.spyOn(client, "invalidateQueries");

      await screen.findByText("OpenAI Prod");
      fireEvent.click(screen.getByRole("button", { name: /^Open$/i }));
      await screen.findByText(/Rate-limit policy override/i);

      fireEvent.click(screen.getByRole("button", { name: /Save policy/i }));
      await waitFor(() => expect(api.upsertRateLimitPolicy).toHaveBeenCalled());
      await waitFor(() => {
        expect(spy).toHaveBeenCalledWith({
          queryKey: adminQueryKeys.ai.rateLimitPolicies(),
        });
        expect(spy).toHaveBeenCalledWith({
          queryKey: adminQueryKeys.ai.connections(),
        });
        expect(spy).toHaveBeenCalledWith({
          queryKey: adminQueryKeys.ai.credentials("openai"),
        });
      });
    },
    30_000,
  );
});
