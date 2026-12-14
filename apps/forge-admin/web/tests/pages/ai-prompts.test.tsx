import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { App, ConfigProvider } from "antd";
import { I18nextProvider } from "react-i18next";
import { MemoryRouter } from "react-router";
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "@/core/i18n";
import { PromptVersionEditor } from "../../src/modules/infra/ai/PromptVersionEditor";
import PromptsPage from "../../src/modules/infra/ai/prompts/page";
import { nextPromptKey } from "../../src/modules/infra/ai/presets";
import {
  mergePromptVariables,
  missingRequiredVariables,
  nextPromptVersionId,
} from "../../src/modules/infra/ai/promptPreview";

const api = vi.hoisted(() => ({
  listPrompts: vi.fn(),
  upsertPrompt: vi.fn(),
  publishPrompt: vi.fn(),
  listRoutes: vi.fn(),
}));

vi.mock("@/modules/infra/ai/api", () => ({
  aiAdminApi: api,
}));

function wrap(ui: React.ReactNode) {
  return render(
    <MemoryRouter>
      <QueryClientProvider
        client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}
      >
        <I18nextProvider i18n={i18n}>
          <ConfigProvider>
            <App>{ui}</App>
          </ConfigProvider>
        </I18nextProvider>
      </QueryClientProvider>
    </MemoryRouter>,
  );
}

describe("AI prompt helpers", () => {
  it("fails missing prompt variables before model test", () => {
    expect(
      missingRequiredVariables(
        [{ content: "Hello {{name}}" }],
        [{ name: "name", required: true }],
        {},
      ),
    ).toEqual(["name"]);
    expect(
      missingRequiredVariables(
        [{ content: "Hello {{name}}" }],
        [{ name: "name", required: true }],
        { name: "Ada" },
      ),
    ).toEqual([]);
  });

  it("merges extracted variables and preserves operator metadata", () => {
    expect(
      mergePromptVariables(
        [{ content: "Hi {{name}}, tenant={{tenant_id}}" }],
        [{ name: "name", required: false, default: "Ada" }],
      ),
    ).toEqual([
      { name: "name", required: false, default: "Ada" },
      { name: "tenant_id", required: true },
    ]);
    expect(nextPromptVersionId(["v1", "v3", "draft"])).toBe("v4");
    expect(nextPromptVersionId([])).toBe("v1");
  });

  it("generates prompt keys from display names", () => {
    expect(nextPromptKey("Assistant system", new Set())).toBe("assistant_system");
    expect(nextPromptKey("Assistant system", new Set(["assistant_system"]))).toBe(
      "assistant_system_2",
    );
  });
});

describe("AI PromptVersionEditor", () => {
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

  afterEach(() => {
    cleanup();
  });

  it("keeps published fields read-only", async () => {
    wrap(
      <PromptVersionEditor
        versionId="v1"
        status="published"
        messages={[{ role: "system", content: "Hi {{name}}" }]}
        variables={[{ name: "name", required: true }]}
        canPublish
      />,
    );
    expect((screen.getByTestId("prompt-message-0") as HTMLTextAreaElement).disabled).toBe(
      true,
    );
    expect(screen.getByTestId("prompt-readonly-hint")).toBeTruthy();
  });

  it("blocks preview when variables are missing", async () => {
    wrap(
      <PromptVersionEditor
        versionId="v1"
        status="draft"
        messages={[{ role: "system", content: "Hi {{name}}" }]}
        variables={[{ name: "name", required: true }]}
        canPublish
      />,
    );
    expect(screen.getByTestId("prompt-missing-vars")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: /^Preview$/i }));
    await waitFor(() => {
      expect(screen.getAllByText(/Missing required variables/i).length).toBeGreaterThan(0);
    });
  });

  it("requires confirmation before publish", async () => {
    const onPublish = vi.fn();
    wrap(
      <PromptVersionEditor
        versionId="v1"
        status="draft"
        messages={[{ role: "system", content: "Hi" }]}
        variables={[]}
        canPublish
        onPublish={onPublish}
      />,
    );
    fireEvent.click(screen.getByTestId("prompt-publish"));
    const dialog = await screen.findByRole("dialog");
    expect(within(dialog).getByText(/Publishing makes this version immutable/i)).toBeTruthy();
    expect(onPublish).not.toHaveBeenCalled();
    fireEvent.click(within(dialog).getByRole("button", { name: /^Publish$/i }));
    await waitFor(() => expect(onPublish).toHaveBeenCalled());
  });

  it("disables publish without permission", () => {
    wrap(
      <PromptVersionEditor
        versionId="v1"
        status="draft"
        messages={[{ role: "system", content: "Hi" }]}
        variables={[]}
        canPublish={false}
      />,
    );
    expect((screen.getByTestId("prompt-publish") as HTMLButtonElement).disabled).toBe(true);
  });
});

describe("AI PromptsPage bindings", () => {
  beforeAll(async () => {
    await i18n.changeLanguage("en-US");
  });

  beforeEach(() => {
    for (const fn of Object.values(api)) fn.mockReset();
    api.listPrompts.mockResolvedValue({
      items: [
        {
          key: "assistant.system",
          display_name: "Assistant system",
          active_version: "v1",
          versions: [
            {
              version_id: "v1",
              status: "draft",
              content_hash: "abc",
              messages: [{ role: "system", content: "Hello {{name}}" }],
            },
          ],
        },
      ],
    });
    api.listRoutes.mockResolvedValue({
      items: [
        {
          key: "assistant.operator.chat",
          display_name: "Assistant operator chat",
          operation: "chat",
          targets: [],
          version: 1,
          prompt_binding: { prompt_key: "assistant.system" },
        },
      ],
    });
  });

  afterEach(() => {
    cleanup();
  });

  it(
    "shows route bindings and drawer action buttons for a draft",
    async () => {
      wrap(<PromptsPage />);
      await screen.findByText("Assistant system");
      fireEvent.click(screen.getByRole("button", { name: /^Edit$/i }));
      await screen.findByTestId("prompt-route-bindings");
      expect(screen.getByTestId("prompt-route-bindings").textContent).toMatch(
        /Assistant operator chat/,
      );
      expect(screen.getByTestId("prompt-drawer-save")).toBeTruthy();
      expect(screen.getByTestId("prompt-drawer-publish")).toBeTruthy();
    },
    30_000,
  );
});
