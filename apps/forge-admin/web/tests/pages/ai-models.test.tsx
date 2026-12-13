import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { App, ConfigProvider } from "antd";
import { I18nextProvider } from "react-i18next";
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "@/core/i18n";
import ModelsPage from "../../src/modules/infra/ai/models/page";
import {
  billingKindOf,
  billingPayload,
  billingValues,
  defaultBillingKind,
  defaultCapabilities,
  deploymentStatus,
  discoveryDraftsFromPreset,
  PRESET_ONLY_OPERATIONS,
  resolveDeploymentSaveId,
  SUPPORTED_OPERATIONS,
} from "../../src/modules/infra/ai/presets";

const api = vi.hoisted(() => ({
  listModels: vi.fn(),
  listConnections: vi.fn(),
  listPresets: vi.fn(),
  upsertModel: vi.fn(),
}));

vi.mock("@/modules/infra/ai/api", () => ({
  aiAdminApi: api,
}));

function renderPage() {
  return render(
    <QueryClientProvider client={new QueryClient()}>
      <I18nextProvider i18n={i18n}>
        <ConfigProvider>
          <App>
            <ModelsPage />
          </App>
        </ConfigProvider>
      </I18nextProvider>
    </QueryClientProvider>,
  );
}

describe("AI ModelsPage helpers", () => {
  it("keeps billing kinds mutually exclusive", () => {
    expect(Object.keys(billingPayload("tokens", { input_per_million: 1 }))).toEqual([
      "tokens",
    ]);
    expect(Object.keys(billingPayload("per_image", { price_per_image: 2 }))).toEqual([
      "per_image",
    ]);
    expect(Object.keys(billingPayload("per_second", { price_per_second: 3 }))).toEqual([
      "per_second",
    ]);
    expect(
      Object.keys(billingPayload("per_character", { price_per_character: 4 })),
    ).toEqual(["per_character"]);
    expect(Object.keys(billingPayload("hybrid", { input_per_million: 1 }))).toEqual([
      "hybrid",
    ]);
  });

  it("marks passed deployments Ready, including preset-only/media", () => {
    for (const op of PRESET_ONLY_OPERATIONS) {
      expect(deploymentStatus(op, "passed")).toBe("ready");
      expect(deploymentStatus(op, "failed")).toBe("conformance");
      expect(deploymentStatus(op, "contract_first")).toBe("config");
    }
    expect(deploymentStatus("chat", "passed")).toBe("ready");
    expect(deploymentStatus("chat", "failed")).toBe("conformance");
    expect(deploymentStatus("chat", "unknown")).toBe("unknown");
  });

  it("offers only supported operations and discovery drafts stay disabled", () => {
    expect(SUPPORTED_OPERATIONS).not.toContain("video_generation");
    expect(SUPPORTED_OPERATIONS).toContain("image_generation");
    expect(SUPPORTED_OPERATIONS).not.toContain("image_edit");
    expect(SUPPORTED_OPERATIONS).not.toContain("realtime");
    expect(deploymentStatus("video_generation", "passed")).toBe("ready");
    const drafts = discoveryDraftsFromPreset("openai", [
      "chat",
      "image_generation",
      "video_generation",
    ]);
    expect(drafts.every((d) => d.enabled === false)).toBe(true);
    expect(drafts.find((d) => d.operation === "image_generation")?.conformance).toBe(
      "contract_first",
    );
    expect(drafts.find((d) => d.operation === "video_generation")?.conformance).toBe(
      "contract_first",
    );
  });

  it("derives typed capabilities and billing round-trips", () => {
    expect(defaultCapabilities("chat")).toMatchObject({
      tools: true,
      json_schema: true,
      streaming: true,
      context_window: 128_000,
    });
    expect(defaultCapabilities("embedding")).toMatchObject({
      tools: false,
      streaming: false,
      context_window: 0,
    });
    for (const kind of [
      "tokens",
      "per_image",
      "per_second",
      "per_character",
      "hybrid",
    ] as const) {
      const payload = billingPayload(kind, {
        input_per_million: 1,
        output_per_million: 2,
        price_per_image: 3,
        price_per_second: 4,
        price_per_character: 5,
      });
      expect(billingKindOf(payload)).toBe(kind);
    }
    expect(
      billingValues(billingPayload("tokens", { input_per_million: 1.5 })),
    ).toEqual({ input_per_million: 1.5, output_per_million: 0 });
    expect(defaultBillingKind("video_generation")).toBe("per_second");
    expect(defaultBillingKind("text_to_speech")).toBe("per_character");
    expect(defaultBillingKind("image_generation")).toBe("per_image");
    expect(defaultBillingKind("translation")).toBe("per_character");
    expect(defaultBillingKind("chat")).toBe("tokens");
  });
});

describe("AI ModelsPage", () => {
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
    api.listModels.mockReset();
    api.listConnections.mockReset();
    api.listPresets.mockReset();
    api.upsertModel.mockReset();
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
            image_generation: {
              adapter_id: "openai_media",
              endpoint_path: "/images/generations",
              method: "post",
            },
          },
          rate_limit_defaults: { chat: { requests_per_minute: 60 } },
          suggested_operations: ["chat", "image_generation"],
        },
      ],
    });
    api.listConnections.mockResolvedValue({
      items: [
        {
          id: "openai",
          preset_id: "openai",
          display_name: "OpenAI",
          base_url: "https://api.openai.com/v1",
          enabled: true,
        },
      ],
    });
    api.listModels.mockResolvedValue({
      items: [
        {
          id: "gpt4",
          alias: "gpt-4o",
          connection_id: "openai",
          upstream_model: "gpt-4o-2024",
          operation: "chat",
          enabled: true,
          conformance: "passed",
          endpoint: {
            adapter_id: "openai_chat",
            endpoint_path: "/chat/completions",
            method: "post",
          },
          capabilities: defaultCapabilities("chat"),
          billing: billingPayload("tokens", { input_per_million: 1 }),
          default_params: {},
        },
        {
          id: "img1",
          alias: "dalle",
          connection_id: "openai",
          upstream_model: "dall-e-3",
          operation: "image_generation",
          enabled: true,
          conformance: "contract_first",
          endpoint: {
            adapter_id: "openai_media",
            endpoint_path: "/images/generations",
            method: "post",
          },
          capabilities: defaultCapabilities("image_generation"),
          billing: billingPayload("per_image", { price_per_image: 0.04 }),
          default_params: {},
        },
        {
          id: "img2",
          alias: "dalle-ready",
          connection_id: "openai",
          upstream_model: "dall-e-3",
          operation: "image_generation",
          enabled: true,
          conformance: "passed",
          endpoint: {
            adapter_id: "openai_media",
            endpoint_path: "/images/generations",
            method: "post",
          },
          capabilities: defaultCapabilities("image_generation"),
          billing: billingPayload("per_image", { price_per_image: 0.04 }),
          default_params: {},
        },
      ],
    });
    api.upsertModel.mockImplementation(async (body: Record<string, unknown>) => ({
      item: body,
    }));
  });

  afterEach(() => {
    cleanup();
  });

  it("keeps alias and upstream model as separate fields", async () => {
    renderPage();
    const alias = await screen.findByText("gpt-4o");
    expect(screen.getByTestId("ai-workspace-summary").textContent).toContain(
      "Ready deployments",
    );
    expect(screen.getByTestId("ai-workspace-summary").textContent).toContain(
      "Operations",
    );
    expect(alias.closest("td")?.getAttribute("data-label")).toBe("Alias");
    expect(screen.getByText("gpt-4o-2024")).toBeTruthy();
    fireEvent.click(screen.getAllByRole("button", { name: /^Edit$/i })[0]);
    expect(await screen.findByTestId("model-alias")).toBeTruthy();
    expect(screen.getByTestId("model-upstream")).toBeTruthy();
    expect((screen.getByTestId("model-alias") as HTMLInputElement).value).toBe("gpt-4o");
    expect((screen.getByTestId("model-upstream") as HTMLInputElement).value).toBe(
      "gpt-4o-2024",
    );
  });

  it("stores exactly one Operation and creates a new Deployment when kind switches", () => {
    expect(resolveDeploymentSaveId("gpt4", "gpt4", "embedding", "chat")).toBe(
      "gpt4_embedding",
    );
    expect(resolveDeploymentSaveId("gpt4", "gpt4", "chat", "chat")).toBe("gpt4");
    expect(resolveDeploymentSaveId(null, "gpt4", "chat")).toBe("gpt4");

    const payload = {
      id: resolveDeploymentSaveId("gpt4", "gpt4", "embedding", "chat"),
      operation: "embedding" as const,
      billing: billingPayload("tokens", { input_per_million: 1 }),
    };
    expect(payload.id).toBe("gpt4_embedding");
    expect(typeof payload.operation).toBe("string");
    expect(payload).not.toHaveProperty("operations");
    expect(Object.keys(payload.billing)).toEqual(["tokens"]);
  });

  it("shows Ready for passed media and Config for contract-first", async () => {
    renderPage();
    await screen.findByTestId("status-img1");
    expect(screen.getByTestId("status-img1").textContent).toBe("Config only");
    expect(screen.getByTestId("status-img2").textContent).toBe("Ready");
    expect(screen.getByTestId("status-gpt4").textContent).toBe("Ready");
  });

  it("discovery creates disabled drafts only", async () => {
    renderPage();
    await screen.findByText("gpt-4o");
    fireEvent.click(screen.getByRole("button", { name: /Discover drafts/i }));
    await waitFor(() => expect(api.upsertModel).toHaveBeenCalled());
    for (const call of api.upsertModel.mock.calls) {
      expect(call[0].enabled).toBe(false);
    }
    expect(api.upsertModel.mock.calls.length).toBeGreaterThan(0);
  });
});
