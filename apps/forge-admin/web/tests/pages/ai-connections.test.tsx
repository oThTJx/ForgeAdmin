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
  deleteConnection: vi.fn(),
  testConnection: vi.fn(),
  listCredentials: vi.fn(),
  upsertCredential: vi.fn(),
  deleteCredential: vi.fn(),
  listRateLimitPolicies: vi.fn(),
  upsertRateLimitPolicy: vi.fn(),
  listPresets: vi.fn(),
  overview: vi.fn(),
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
    "never renders secret values after save and keeps the credential id on rotate",
    async () => {
      const { client } = wrap(<CredentialPool connectionId="openai" />);

      await screen.findByText("primary");
      expect(screen.queryByText(/sk-/i)).toBeNull();
      expect(screen.getByTestId("health-cred_1").textContent).toMatch(/Cooling until/);

      fireEvent.click(screen.getByRole("button", { name: /Rotate secret/i }));
      const modal = await screen.findByRole("dialog");
      expect(within(modal).queryByLabelText(/^ID$/i)).toBeNull();
      const secretInput = within(modal).getByPlaceholderText(/Leave blank to keep/i);
      expect((secretInput as HTMLInputElement).value).toBe("");
      fireEvent.change(secretInput, { target: { value: "sk-new-secret-value" } });
      fireEvent.click(within(modal).getByRole("button", { name: /^Save$/i }));

      await waitFor(() => expect(api.upsertCredential).toHaveBeenCalled());
      expect(api.upsertCredential.mock.calls[0][1].id).toBe("cred_1");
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
      expect(within(modal).queryByLabelText(/^ID$/i)).toBeNull();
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

describe("AI ConnectionsPage", () => {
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
    api.listPresets.mockResolvedValue({
      items: [
        {
          id: "openai",
          version: 1,
          display_name: "OpenAI",
          auth: "bearer",
          docs_url: "https://platform.openai.com/docs/api-reference/introduction",
          default_base_url: "https://api.openai.com/v1",
          operation_defaults: {
            chat: {
              adapter_id: "openai_chat",
              endpoint_path: "/chat/completions",
              method: "post",
            },
          },
          rate_limit_defaults: {
            chat: {
              requests_per_minute: 500,
              tokens_per_minute: 200_000,
              max_concurrency: 32,
            },
          },
          suggested_operations: ["chat"],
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
    api.overview.mockResolvedValue({
      control_plane_version: 1,
      connections: 1,
      credentials: 0,
      deployments: 0,
      routes: 1,
      prompts: 0,
      rate_limit_policies: 1,
      budget_policies: 0,
      effective_routes: [
        {
          route: "assistant.operator.chat",
          operation: "chat",
          status: "blocked",
          eligible: [],
          configured_targets: [],
          admission: "openai_rate",
          route_version: 1,
        },
      ],
      effective_ready: 0,
      effective_blocked: 1,
    });
    api.listCredentials.mockResolvedValue({ items: [] });
    api.upsertConnection.mockResolvedValue({ item: {} });
    api.upsertRateLimitPolicy.mockResolvedValue({ item: { id: "openai_rate" } });
    api.deleteConnection.mockResolvedValue({ ok: true });
  });

  afterEach(() => {
    cleanup();
  });

  it(
    "invalidates connection and policy queries when saving rate-limit policy",
    async () => {
      const { client } = wrap(<ConnectionsPage />);
      const spy = vi.spyOn(client, "invalidateQueries");

      await screen.findByText("OpenAI Prod", {}, { timeout: 15_000 });
      fireEvent.click(
        screen.getByRole("button", { name: /Credentials & limits/i }),
      );
      await screen.findByRole(
        "button",
        { name: /Save policy/i },
        { timeout: 15_000 },
      );

      fireEvent.click(screen.getByRole("button", { name: /Save policy/i }));
      await waitFor(
        () =>
          expect(api.upsertRateLimitPolicy).toHaveBeenCalledWith(
            expect.objectContaining({ id: "openai_rate" }),
          ),
        { timeout: 15_000 },
      );
      await waitFor(
        () => {
          expect(spy).toHaveBeenCalledWith({
            queryKey: adminQueryKeys.ai.rateLimitPolicies(),
          });
          expect(spy).toHaveBeenCalledWith({
            queryKey: adminQueryKeys.ai.connections(),
          });
          expect(spy).toHaveBeenCalledWith({
            queryKey: adminQueryKeys.ai.credentials("openai"),
          });
        },
        { timeout: 15_000 },
      );
    },
    30_000,
  );

  it(
    "fills a new connection from a preset without asking for an id",
    async () => {
      wrap(<ConnectionsPage />);

      await screen.findByText("OpenAI Prod");
      fireEvent.click(screen.getByRole("button", { name: /Add connection/i }));
      const drawer = await screen.findByRole("dialog");

      expect(within(drawer).queryByLabelText(/^ID$/i)).toBeNull();
      const presetInput = within(drawer).getByTestId("connection-preset");
      const selector = presetInput.closest(".ant-select") ?? presetInput;
      fireEvent.mouseDown(selector.querySelector("input") ?? selector);

      const dropdown = await waitFor(() => {
        const element = document.querySelector(".ant-select-dropdown");
        if (!element) throw new Error("preset dropdown not open");
        return element as HTMLElement;
      });
      fireEvent.click(within(dropdown).getByText("OpenAI"));

      expect(
        (within(drawer).getByTestId("connection-display-name") as HTMLInputElement)
          .value,
      ).toBe("OpenAI");
      expect(
        (within(drawer).getByTestId("connection-base-url") as HTMLInputElement)
          .value,
      ).toBe("https://api.openai.com/v1");
      expect(await within(drawer).findByText("Bearer token")).toBeTruthy();
      expect(within(drawer).getByRole("link", { name: /Official docs/i })).toBeTruthy();

      fireEvent.click(within(drawer).getByRole("button", { name: /^Save$/i }));

      await waitFor(() =>
        expect(api.upsertConnection).toHaveBeenCalledWith(
          expect.objectContaining({
            id: "openai_2",
            preset_id: "openai",
            display_name: "OpenAI",
            base_url: "https://api.openai.com/v1",
            enabled: true,
          }),
        ),
      );
    },
    30_000,
  );
});
