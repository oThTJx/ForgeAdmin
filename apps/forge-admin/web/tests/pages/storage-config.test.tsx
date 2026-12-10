import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { App, ConfigProvider } from "antd";
import { I18nextProvider } from "react-i18next";
import { MemoryRouter } from "react-router";
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import { DIALOG_WIDTHS } from "../../src/admin";
import { adminQueryKeys } from "../../src/admin/query/keys";
import i18n from "../../src/i18n";
import { StorageConfigPage } from "../../src/admin/modules/storage/StorageConfigPage";

const api = vi.hoisted(() => ({
  list: vi.fn(),
  put: vi.fn(),
  test: vi.fn(),
  disable: vi.fn(),
  settings: vi.fn(),
  updateBoundary: vi.fn(),
  create: vi.fn(),
  update: vi.fn(),
  disablePolicy: vi.fn(),
}));

vi.mock("@/runtime/forge-client", () => ({
  adminApi: {
    integrations: {
      list: api.list,
      put: api.put,
      test: api.test,
      disable: api.disable,
    },
    storagePolicies: {
      settings: api.settings,
      updateBoundary: api.updateBoundary,
      create: api.create,
      update: api.update,
      disable: api.disablePolicy,
    },
  },
}));

vi.mock("@/admin/auth/identity", () => ({
  useIdentity: () => ({
    data: { permissions: ["*", "storage.policies.read", "storage.policies.manage"] },
  }),
}));

function wrap(ui: React.ReactNode) {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  const view = render(
    <MemoryRouter>
      <QueryClientProvider client={client}>
        <I18nextProvider i18n={i18n}>
          <ConfigProvider>
            <App>{ui}</App>
          </ConfigProvider>
        </I18nextProvider>
      </QueryClientProvider>
    </MemoryRouter>,
  );
  return { client, view };
}

const formats = [
  {
    id: "png",
    kind: "image",
    name: { "zh-CN": "PNG", "en-US": "PNG" },
    content_type: "image/png",
    extensions: ["png"],
    image: true,
  },
  {
    id: "jpeg",
    kind: "image",
    name: { "zh-CN": "JPEG", "en-US": "JPEG" },
    content_type: "image/jpeg",
    extensions: ["jpg", "jpeg"],
    image: true,
  },
];

describe("storage config page", () => {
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
    for (const fn of Object.values(api)) fn.mockReset();
    api.list.mockResolvedValue({
      providers: [
        {
          provider_key: "local",
          kind: "storage",
          title: { "zh-CN": "本地存储", "en-US": "Local storage" },
          description: { "zh-CN": "本地磁盘", "en-US": "Local disk" },
          probe_mode: "connectivity",
          secret_fields: [],
          config_fields: ["root"],
          fields: [
            {
              key: "root",
              label: { "zh-CN": "根目录", "en-US": "Root" },
              control: "text",
              required: true,
              secret: false,
              options: [],
              placeholder: { "zh-CN": "", "en-US": "" },
              help: { "zh-CN": "", "en-US": "" },
              default_value: "./data",
            },
          ],
          connection: {
            enabled: true,
            config: { root: "./data" },
            status: "verified",
            source: "manual",
            secrets_configured: [],
          },
        },
      ],
      catalog: [],
    });
    api.settings.mockResolvedValue({
      data: {
        boundary: {
          revision: 1,
          max_file_bytes: 20 * 1024 * 1024,
          allowed_formats: ["png", "jpeg"],
          max_image_width: 8192,
          max_image_height: 8192,
          max_image_pixels: 32_000_000,
          quota_bytes_per_owner: 0,
          upload_intent_ttl_secs: 900,
          updated_at_unix: 1,
          updated_by: "system",
        },
        policies: [
          {
            policy: {
              key: "avatar",
              name_zh: "头像",
              name_en: "Avatar",
              description_zh: "头像上传",
              description_en: "Avatar uploads",
              enabled: true,
              built_in: true,
              revision: 1,
              overrides: {
                max_file_bytes: 2 * 1024 * 1024,
                allowed_formats: ["png", "jpeg"],
              },
              updated_at_unix: 1,
              updated_by: "system",
            },
            effective: {
              policy_key: "avatar",
              boundary_revision: 1,
              policy_revision: 1,
              max_file_bytes: 2 * 1024 * 1024,
              allowed_formats: ["png", "jpeg"],
              max_image_width: 2048,
              max_image_height: 2048,
              max_image_pixels: 4_000_000,
              quota_bytes_per_owner: 0,
              upload_intent_ttl_secs: 900,
            },
          },
        ],
        formats,
        actions: { can_manage: true },
      },
    });
    api.updateBoundary.mockResolvedValue({ data: {} });
    api.update.mockResolvedValue({ data: { policy: {} } });
  });

  afterEach(() => cleanup());

  it("shows provider and policy tabs without mixing save scopes", async () => {
    wrap(<StorageConfigPage />);
    await screen.findByRole("tab", { name: "Upload policies" });
    expect(screen.getByRole("tab", { name: "Storage backend" })).toBeTruthy();
  });

  it(
    "edits a purpose policy in a wide drawer and sends its revision",
    async () => {
      wrap(<StorageConfigPage />);
      await waitFor(() => expect(api.settings).toHaveBeenCalled());
      fireEvent.click(await screen.findByRole("tab", { name: "Upload policies" }));
      fireEvent.click(await screen.findByRole("button", { name: /Edit Avatar/i }));
      expect(DIALOG_WIDTHS.formDrawerWide).toBe(720);
      expect(screen.getByRole("dialog")).toBeTruthy();
      fireEvent.click(screen.getByRole("button", { name: /^Save$/i }));
      await waitFor(() =>
        expect(api.update).toHaveBeenCalledWith(
          "avatar",
          expect.objectContaining({ expected_revision: 1 }),
        ),
      );
    },
    60_000,
  );

  it("renders conflict details when a boundary update would invalidate policies", async () => {
    api.updateBoundary.mockRejectedValue(
      new Error("avatar: max_file_bytes exceeds boundary"),
    );
    wrap(<StorageConfigPage />);
    await waitFor(() => expect(api.settings).toHaveBeenCalled());
    fireEvent.click(await screen.findByRole("tab", { name: "Upload policies" }));
    await screen.findByText(/Global upload boundary/i);
    fireEvent.click(screen.getByRole("button", { name: /Save boundary/i }));
    await screen.findByText(/avatar: max_file_bytes/);
  });

  it(
    "creates a custom upload policy",
    async () => {
      api.create.mockResolvedValue({ data: { policy: {} } });
      wrap(<StorageConfigPage />);
      fireEvent.click(await screen.findByRole("tab", { name: "Upload policies" }));
      await screen.findByText("Named upload policies");

      fireEvent.click(await screen.findByRole("button", { name: /New policy/i }));
      fireEvent.change(screen.getByLabelText("Policy key"), {
        target: { value: "listing-image" },
      });
      fireEvent.change(screen.getByLabelText("English name"), {
        target: { value: "Listing image" },
      });
      fireEvent.change(screen.getByLabelText("Chinese name"), {
        target: { value: "商品图" },
      });
      fireEvent.click(screen.getByRole("button", { name: "Save" }));

      await waitFor(() =>
        expect(api.create).toHaveBeenCalledWith(
          expect.objectContaining({
            key: "listing-image",
            name_en: "Listing image",
            name_zh: "商品图",
            enabled: true,
          }),
        ),
      );
    },
    30_000,
  );

  it("invalidates file capabilities after saving policy settings", async () => {
    const { client } = wrap(<StorageConfigPage />);
    const capabilityKey = adminQueryKeys.storage.capabilities();
    client.setQueryData(capabilityKey, { default_policy: { max_file_bytes: 1 } });
    fireEvent.click(await screen.findByRole("tab", { name: "Upload policies" }));
    await screen.findByText("Global upload boundary");
    fireEvent.click(screen.getByRole("button", { name: /Save boundary/i }));
    await waitFor(() =>
      expect(client.getQueryState(capabilityKey)?.isInvalidated).toBe(true),
    );
  });

  it("warns before switching tabs with unsaved boundary changes", async () => {
    wrap(<StorageConfigPage />);
    fireEvent.click(await screen.findByRole("tab", { name: "Upload policies" }));
    await screen.findByText("Global upload boundary");
    fireEvent.change(screen.getByLabelText("Max file size (MiB)"), {
      target: { value: "5" },
    });
    fireEvent.click(screen.getByRole("tab", { name: "Storage backend" }));
    await screen.findAllByText("Discard unsaved changes?");
    fireEvent.click(screen.getAllByRole("button", { name: "Discard changes" })[0]!);
    await waitFor(() =>
      expect(
        screen.getByRole("tab", { name: "Storage backend" }).getAttribute(
          "aria-selected",
        ),
      ).toBe("true"),
    );
  });

  it(
    "warns before closing a dirty policy drawer",
    async () => {
      wrap(<StorageConfigPage />);
      fireEvent.click(await screen.findByRole("tab", { name: "Upload policies" }));
      fireEvent.click(await screen.findByRole("button", { name: /Edit Avatar/i }));
      fireEvent.change(screen.getByLabelText("English name"), {
        target: { value: "Changed avatar" },
      });
      fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
      await screen.findAllByText("Discard unsaved changes?");
    },
    30_000,
  );
});
