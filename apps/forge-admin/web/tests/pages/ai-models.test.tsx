import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { App, ConfigProvider } from "antd";
import { I18nextProvider } from "react-i18next";
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "../../src/i18n";
import { ModelsPage } from "../../src/admin/modules/ai/ModelsPage";
import {
  billingPayload,
  deploymentStatus,
  discoveryDraftsFromPreset,
  PRESET_ONLY_OPERATIONS,
  resolveDeploymentSaveId,
  SUPPORTED_OPERATIONS,
} from "../../src/admin/modules/ai/presets";

const api = vi.hoisted(() => ({
  listModels: vi.fn(),
  listConnections: vi.fn(),
  upsertModel: vi.fn(),
}));

vi.mock("@/admin/modules/ai/api", () => ({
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

  it("never marks preset-only/media deployments Ready", () => {
    for (const op of PRESET_ONLY_OPERATIONS) {
      expect(deploymentStatus(op, "passed")).toBe("config");
      expect(deploymentStatus(op, "failed")).toBe("conformance");
      expect(deploymentStatus(op, "contract_first")).toBe("config");
    }
    expect(deploymentStatus("chat", "passed")).toBe("ready");
    expect(deploymentStatus("chat", "failed")).toBe("conformance");
    expect(deploymentStatus("chat", "unknown")).toBe("unknown");
  });

  it("offers only supported operations and discovery drafts stay disabled", () => {
    expect(SUPPORTED_OPERATIONS).not.toContain("image_edit");
    expect(SUPPORTED_OPERATIONS).not.toContain("realtime");
    const drafts = discoveryDraftsFromPreset("openai", ["chat", "image_generation"]);
    expect(drafts.every((d) => d.enabled === false)).toBe(true);
    expect(drafts.find((d) => d.operation === "image_generation")?.conformance).toBe(
      "contract_first",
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
    api.upsertModel.mockReset();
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
          endpoint: { adapter_id: "openai_chat", endpoint_path: "/chat/completions" },
        },
        {
          id: "img1",
          alias: "dalle",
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

  it("shows Config/Conformance for preset-only media and never Ready", async () => {
    renderPage();
    await screen.findByTestId("status-img1");
    expect(screen.getByTestId("status-img1").textContent).toBe("Config only");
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
