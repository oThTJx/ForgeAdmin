import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { App, ConfigProvider } from "antd";
import { I18nextProvider } from "react-i18next";
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "@/core/i18n";
import ModelsPage from "../../src/modules/infra/ai/models/page";
import {
  adaptersForOperation,
  billingKindsForOperation,
  billingPayload,
  capabilityFieldsForOperation,
  decodeBilling,
  defaultBillingKind,
  defaultCapabilities,
  defaultEndpoint,
  deploymentStatus,
  endpointPathForAdapter,
  mergeCatalogWithLive,
  PRESET_ONLY_OPERATIONS,
  REGISTERED_ADAPTERS,
  SUPPORTED_OPERATIONS,
} from "../../src/modules/infra/ai/presets";

const api = vi.hoisted(() => ({
  listModels: vi.fn(),
  listConnections: vi.fn(),
  listPresets: vi.fn(),
  listRateLimitPolicies: vi.fn(),
  upsertModel: vi.fn(),
  upsertRateLimitPolicy: vi.fn(),
  discoverConnectionModels: vi.fn(),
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

  it("offers only supported operations", () => {
    expect(SUPPORTED_OPERATIONS).not.toContain("video_generation");
    expect(SUPPORTED_OPERATIONS).toContain("image_generation");
    expect(SUPPORTED_OPERATIONS).not.toContain("image_edit");
    expect(SUPPORTED_OPERATIONS).not.toContain("realtime");
    expect(deploymentStatus("video_generation", "passed")).toBe("ready");
    expect(deploymentStatus("image_generation", "contract_first")).toBe("config");
  });

  it("maps media defaults to openai_media endpoints and billing", () => {
    expect(defaultEndpoint("video_generation")).toEqual({
      adapter_id: "openai_media",
      endpoint_path: "/videos",
    });
    expect(defaultEndpoint("image_generation")).toEqual({
      adapter_id: "openai_media",
      endpoint_path: "/images/generations",
    });
    expect(defaultEndpoint("speech_to_text")).toEqual({
      adapter_id: "openai_media",
      endpoint_path: "/audio/transcriptions",
    });
    expect(defaultEndpoint("text_to_speech")).toEqual({
      adapter_id: "openai_media",
      endpoint_path: "/audio/speech",
    });
    expect(defaultEndpoint("rerank")).toEqual({
      adapter_id: "openai_rerank",
      endpoint_path: "/rerank",
    });
    expect(defaultEndpoint("translation")).toEqual({
      adapter_id: "translation",
      endpoint_path: "/v1/translate",
    });
    expect(defaultBillingKind("video_generation")).toBe("per_second");
    expect(defaultBillingKind("text_to_speech")).toBe("per_character");
    expect(defaultBillingKind("image_generation")).toBe("per_image");
    expect(defaultBillingKind("translation")).toBe("per_character");
    expect(defaultBillingKind("chat")).toBe("tokens");
  });

  it("lists adapters for an operation and keeps a saved unknown value", () => {
    expect(REGISTERED_ADAPTERS).toEqual([
      "openai_chat",
      "openai_responses",
      "anthropic_messages",
      "openai_embeddings",
      "openai_rerank",
      "translation",
      "openai_media",
      "openai_realtime",
    ]);
    expect(adaptersForOperation("chat")).toEqual([
      "openai_chat",
      "openai_responses",
      "anthropic_messages",
    ]);
    expect(adaptersForOperation("embedding")).toEqual(["openai_embeddings"]);
    expect(adaptersForOperation("image_generation")).toEqual(["openai_media"]);
    expect(adaptersForOperation("chat", "custom_adapter")).toEqual([
      "openai_chat",
      "openai_responses",
      "anthropic_messages",
      "custom_adapter",
    ]);
    expect(endpointPathForAdapter("openai_responses", "chat")).toBe("/responses");
    expect(endpointPathForAdapter("anthropic_messages", "chat")).toBe("/v1/messages");
    expect(endpointPathForAdapter("openai_media", "image_generation")).toBe(
      "/images/generations",
    );
    expect(endpointPathForAdapter("openai_media", "speech_to_text")).toBe(
      "/audio/transcriptions",
    );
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
    api.listRateLimitPolicies.mockReset();
    api.upsertModel.mockReset();
    api.upsertRateLimitPolicy.mockReset();
    api.discoverConnectionModels.mockReset();
    api.discoverConnectionModels.mockResolvedValue({
      connection_id: "openai",
      credential_id: "cred_1",
      auth: "bearer",
      items: [{ id: "gpt-4o-live" }],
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
    api.listPresets.mockResolvedValue({
      items: [
        {
          id: "openai",
          display_name: "OpenAI",
          auth: "bearer",
          default_base_url: "https://api.openai.com/v1",
          suggested_operations: ["chat", "embedding", "image_generation"],
          suggested_models: [
            {
              upstream_model: "gpt-4o-mini",
              operation: "chat",
              label: "GPT-4o mini",
              input_per_million: 0.15,
              output_per_million: 0.6,
            },
          ],
          operation_defaults: {
            chat: {
              adapter_id: "openai_chat",
              endpoint_path: "/chat/completions",
            },
            image_generation: {
              adapter_id: "openai_media",
              endpoint_path: "/images/generations",
            },
          },
        },
      ],
    });
    api.listRateLimitPolicies.mockResolvedValue({
      items: [
        {
          id: "deploy:gpt4_rate",
          version: 1,
          requests_per_minute: 60,
          tokens_per_minute: 100000,
          max_concurrency: 5,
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
          endpoint: { adapter_id: "openai_chat", endpoint_path: "/chat/completions" },
          capabilities: {
            tools: true,
            json_schema: true,
            streaming: true,
            vision: true,
            context_window: 200000,
            max_output_tokens: 16000,
          },
        },
        {
          id: "img1",
          alias: "dalle",
          connection_id: "openai",
          upstream_model: "dall-e-3",
          operation: "image_generation",
          enabled: true,
          conformance: "contract_first",
        },
        {
          id: "img2",
          alias: "dalle-ready",
          connection_id: "openai",
          upstream_model: "dall-e-3",
          operation: "image_generation",
          enabled: true,
          conformance: "passed",
        },
      ],
    });
    api.upsertModel.mockImplementation(async (body: Record<string, unknown>) => ({
      item: body,
    }));
    api.upsertRateLimitPolicy.mockResolvedValue({
      item: { id: "deploy:gpt4_rate", version: 2 },
    });
  });

  afterEach(() => {
    cleanup();
  });

  it("keeps alias and model id as separate fields and loads model rate limits", async () => {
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
    await waitFor(() => {
      expect((screen.getByTestId("model-alias") as HTMLInputElement).value).toBe(
        "gpt-4o",
      );
      expect(
        (screen.getByTestId("model-upstream") as HTMLInputElement).value,
      ).toBe("gpt-4o-2024");
    });
    expect(screen.getByText("Model rate limit")).toBeTruthy();
    expect(screen.getByTestId("model-rpm")).toBeTruthy();
    await waitFor(() => {
      const rpm = screen.getByTestId("model-rpm");
      const input = rpm.querySelector("input") ?? rpm;
      expect((input as HTMLInputElement).value).toBe("60");
    });
    await waitFor(() => {
      const context = screen.getByTestId("model-context-window");
      const input = context.querySelector("input") ?? context;
      expect((input as HTMLInputElement).value).toBe("200000");
      const maxOut = screen.getByTestId("model-cap-max-output");
      const maxInput = maxOut.querySelector("input") ?? maxOut;
      expect((maxInput as HTMLInputElement).value).toBe("16000");
    });
  });

  it("merges live model ids with curated catalog without duplicating priced rows", () => {
    const merged = mergeCatalogWithLive(
      [
        {
          upstream_model: "gpt-4o-mini",
          operation: "chat",
          label: "GPT-4o mini",
          input_per_million: 0.15,
        },
      ],
      ["gpt-4o-mini", "gpt-4o", ""],
      "chat",
    );
    expect(merged).toEqual([
      {
        upstream_model: "gpt-4o",
        operation: "chat",
      },
      {
        upstream_model: "gpt-4o-mini",
        operation: "chat",
        label: "GPT-4o mini",
        input_per_million: 0.15,
      },
    ]);
  });

  it("decodes stored billing without collapsing it to tokens", () => {
    expect(
      decodeBilling({ per_image: { price_per_image: 0.04 } }),
    ).toEqual({ billing_kind: "per_image", price_per_image: 0.04 });
    expect(
      decodeBilling({
        hybrid: [
          { tokens: { input_per_million: 1, output_per_million: 2 } },
          { per_image: { price_per_image: 0.04 } },
        ],
      }),
    ).toEqual({
      billing_kind: "hybrid",
      input_per_million: 1,
      output_per_million: 2,
      price_per_image: 0.04,
    });
    expect(
      Object.keys(billingPayload("per_image", { price_per_image: 3 })),
    ).toEqual(["per_image"]);
  });

  it("links billing kinds and capability fields to the operation", () => {
    expect(billingKindsForOperation("embedding")).toEqual(["tokens", "hybrid"]);
    expect(billingKindsForOperation("image_generation")).toEqual([
      "per_image",
      "hybrid",
    ]);
    expect(billingKindsForOperation("text_to_speech")).toContain("per_character");
    expect(capabilityFieldsForOperation("chat")).toContain("tools");
    expect(capabilityFieldsForOperation("embedding")).toEqual([
      "embedding_dimensions",
    ]);
    expect(capabilityFieldsForOperation("image_generation")).toEqual([]);
    expect(defaultCapabilities("chat").context_window).toBe(128000);
    expect(defaultCapabilities("embedding").tools).toBe(false);
  });

  it("shows Ready for passed media and Config for contract-first", async () => {
    renderPage();
    await screen.findByTestId("status-img1");
    expect(screen.getByTestId("status-img1").textContent).toBe("Config only");
    expect(screen.getByTestId("status-img2").textContent).toBe("Ready");
    expect(screen.getByTestId("status-gpt4").textContent).toBe("Ready");
  });

  it("does not expose catalog seed action", async () => {
    renderPage();
    await screen.findByText("gpt-4o");
    expect(screen.queryByRole("button", { name: /Add from catalog/i })).toBeNull();
  });

  it("loads live models without submitting the drawer form", async () => {
    renderPage();
    await screen.findByText("gpt-4o");
    fireEvent.click(screen.getAllByRole("button", { name: /^Edit$/i })[0]);
    await screen.findByTestId("load-live-models");
    await waitFor(() => {
      expect(
        (screen.getByTestId("model-upstream") as HTMLInputElement).value,
      ).toBe("gpt-4o-2024");
    });
    fireEvent.click(screen.getByTestId("load-live-models"));
    await waitFor(() =>
      expect(api.discoverConnectionModels).toHaveBeenCalledWith("openai"),
    );
    expect(api.upsertModel).not.toHaveBeenCalled();
    expect(screen.getByTestId("model-alias")).toBeTruthy();
    expect(screen.getByRole("button", { name: /^Save$/i })).toBeTruthy();
  });

  it("saves deployment rate-limit policy with the model", async () => {
    renderPage();
    await screen.findByText("gpt-4o");
    fireEvent.click(screen.getAllByRole("button", { name: /^Edit$/i })[0]);
    await screen.findByTestId("model-rpm");
    fireEvent.click(screen.getByRole("button", { name: /^Save$/i }));
    await waitFor(() => expect(api.upsertModel).toHaveBeenCalled());
    await waitFor(() =>
      expect(api.upsertRateLimitPolicy).toHaveBeenCalledWith(
        expect.objectContaining({
          id: "deploy:gpt4_rate",
          requests_per_minute: 60,
          tokens_per_minute: 100000,
          max_concurrency: 5,
          expected_version: 1,
        }),
      ),
    );
  });
});
