import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { App, ConfigProvider } from "antd";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { I18nextProvider } from "react-i18next";
import { MemoryRouter } from "react-router";
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import {
  fieldVisible,
  fieldRequired,
  orderProviders,
  resolveUploadTarget,
  backendIdentityChanged,
  type ProviderCard,
} from "../../src/modules/infra/integrations/model";
import i18n from "@/core/i18n";
import FilesPage from "../../src/modules/ops/files/page";

const api = vi.hoisted(() => ({
  files: vi.fn(),
  fileCapabilities: vi.fn(),
  createUploadUrl: vi.fn(),
  completeUpload: vi.fn(),
  reaperFiles: vi.fn(),
  downloadFile: vi.fn(),
  deleteFile: vi.fn(),
}));

vi.mock("@/runtime/forge-client", () => ({
  adminApi: api,
  client: { baseUrl: "/api" },
}));

const uploadHelpers = vi.hoisted(() => ({
  sha256Hex: vi.fn(async (): Promise<string | null> => "a".repeat(64)),
  uploadWithProgress: vi.fn(() => ({
    promise: Promise.resolve(),
    abort: vi.fn(),
  })),
}));

vi.mock("@/modules/infra/storage/upload", async () => {
  const actual = await vi.importActual<typeof import("@/modules/infra/storage/upload")>(
    "@/modules/infra/storage/upload",
  );
  return {
    ...actual,
    sha256Hex: uploadHelpers.sha256Hex,
    uploadWithProgress: uploadHelpers.uploadWithProgress,
  };
});

vi.mock("@/core/auth/identity", () => ({
  useIdentity: () => ({
    data: { permissions: ["*", "storage.upload", "storage.delete"] },
  }),
}));

function provider(provider_key: string, kind = "storage"): ProviderCard {
  return {
    provider_key,
    kind,
    title: { "en-US": provider_key },
    secret_fields: [],
    config_fields: [],
    fields: [],
    connection: null,
  };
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

function defaultCapabilities(overrides?: {
  max_file_bytes?: number;
}) {
  const max_file_bytes = overrides?.max_file_bytes ?? 2 * 1024 * 1024;
  return {
    upload_mode: "api_proxy" as const,
    provider: "local",
    backend_fingerprint: "local:test",
    quota_bytes_per_owner: 0,
    default_policy: {
      policy_key: "default",
      boundary_revision: 1,
      policy_revision: 1,
      max_file_bytes,
      allowed_formats: ["png", "jpeg"],
      max_image_width: 4096,
      max_image_height: 4096,
      max_image_pixels: 16_777_216,
      quota_bytes_per_owner: 0,
      upload_intent_ttl_secs: 900,
    },
    format_catalog: formats,
  };
}

function wrap(ui: React.ReactNode) {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  return render(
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
}

async function openUploadModal() {
  await waitFor(
    () => {
      const trigger = screen.getByRole("button", { name: /Upload/i });
      expect(trigger.hasAttribute("disabled")).toBe(false);
    },
    { timeout: 15_000 },
  );
  fireEvent.click(screen.getByRole("button", { name: /Upload/i }));
  await screen.findByText(/Click or drop a file here/i);
}

function fileInput(): HTMLInputElement {
  const input = document.querySelector('input[type="file"]');
  if (!(input instanceof HTMLInputElement)) {
    throw new Error("file input missing");
  }
  return input;
}

async function chooseFile(file: File) {
  await openUploadModal();
  fireEvent.change(fileInput(), { target: { files: [file] } });
}

describe("storage presentation helpers", () => {
  it("storage_config_lists_local_first", () => {
    expect(
      orderProviders("storage", [provider("s3"), provider("local")]).map(
        (item) => item.provider_key,
      ),
    ).toEqual(["local", "s3"]);
  });

  it("s3_static_mode_shows_credentials", () => {
    expect(
      fieldVisible(
        {
          key: "access_key_id",
          label: { "en-US": "Access key ID" },
          control: "text",
          required: false,
          secret: false,
          options: [],
          placeholder: {},
          help: {},
          visible_when: { key: "credential_mode", equals: "static" },
        },
        { credential_mode: "static" },
      ),
    ).toBe(true);
    expect(
      fieldRequired(
        {
          key: "access_key_id",
          label: { "en-US": "Access key ID" },
          control: "text",
          required: false,
          secret: false,
          options: [],
          placeholder: {},
          help: {},
          visible_when: { key: "credential_mode", equals: "static" },
          required_when: { key: "credential_mode", equals: "static" },
        },
        { credential_mode: "static" },
      ),
    ).toBe(true);
  });

  it("s3_ambient_mode_hides_static_credentials", () => {
    expect(
      fieldVisible(
        {
          key: "secret_access_key",
          label: { "en-US": "Secret" },
          control: "password",
          required: false,
          secret: true,
          options: [],
          placeholder: {},
          help: {},
          visible_when: { key: "credential_mode", equals: "static" },
        },
        { credential_mode: "ambient" },
      ),
    ).toBe(false);
  });

  it("file_upload_resolves_api_proxy_against_admin_base", () => {
    expect(
      resolveUploadTarget("/api", {
        delivery: "api_proxy",
        url: "/files/upload?token=abc",
        headers: { "content-type": "image/png" },
      }),
    ).toEqual({
      url: "/api/files/upload?token=abc",
      method: "PUT",
      headers: { "content-type": "image/png" },
    });
  });

  it("file_upload_resolves_direct_without_admin_base", () => {
    expect(
      resolveUploadTarget("/api", {
        delivery: "direct",
        url: "https://cdn.example.com/k?x=1",
        method: "PUT",
        headers: { "content-type": "image/png" },
      }),
    ).toEqual({
      url: "https://cdn.example.com/k?x=1",
      method: "PUT",
      headers: { "content-type": "image/png" },
    });
  });

  it("backend_identity_change_requires_warning", () => {
    const s3 = provider("s3");
    s3.connection = {
      enabled: true,
      config: {
        bucket: "old-bucket",
        region: "auto",
        endpoint: "https://s3.example.com",
        prefix: "objects",
        addressing_style: "path",
      },
      status: "applied",
      source: "db",
      secrets_configured: [],
    };
    expect(
      backendIdentityChanged(s3, {
        bucket: "new-bucket",
        region: "auto",
        endpoint: "https://s3.example.com",
        prefix: "objects",
        addressing_style: "path",
      }),
    ).toBe(true);
    expect(
      backendIdentityChanged(s3, {
        bucket: "old-bucket",
        region: "auto",
        endpoint: "https://s3.example.com",
        prefix: "objects",
        addressing_style: "path",
      }),
    ).toBe(false);
  });

  it("file_page_has_no_base64_fallback", () => {
    const source = readFileSync(
      resolve(process.cwd(), "src/modules/ops/files/page.tsx"),
      "utf8",
    );
    expect(source).not.toContain("fileToBase64");
    expect(source).not.toContain("uploadFile(");
  });
});

describe("files page upload capabilities", () => {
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
    cleanup();
    for (const fn of Object.values(api)) fn.mockReset();
    uploadHelpers.sha256Hex.mockReset();
    uploadHelpers.uploadWithProgress.mockReset();
    uploadHelpers.sha256Hex.mockResolvedValue("a".repeat(64));
    uploadHelpers.uploadWithProgress.mockReturnValue({
      promise: Promise.resolve(),
      abort: vi.fn(),
    });
    api.files.mockResolvedValue({
      data: [],
      total: 0,
      usage_bytes: 0,
      quota_bytes: 0,
    });
    api.fileCapabilities.mockResolvedValue(defaultCapabilities());
    api.createUploadUrl.mockResolvedValue({
      intent_id: "intent-1",
      delivery: "api_proxy",
      method: "PUT",
      url: "/files/upload?token=abc",
      key: "objects/a",
      expires_at: 1,
      headers: { "content-type": "image/jpeg" },
    });
    api.completeUpload.mockResolvedValue({
      data: {
        id: "f1",
        name: "photo.jpeg",
        size: 1,
        content_type: "image/jpeg",
      },
    });
  });

  afterEach(() => {
    cleanup();
  });

  it("uses the default policy limit instead of hard-coded 20 MB", async () => {
    api.fileCapabilities.mockResolvedValue(
      defaultCapabilities({ max_file_bytes: 2 * 1024 * 1024 }),
    );
    wrap(<FilesPage />);
    await openUploadModal();
    expect(await screen.findByText(/2 MiB/)).toBeTruthy();
    expect(screen.queryByText(/20 MB/)).toBeNull();
  });

  it(
    "shows the proxy upload hint from capabilities",
    async () => {
      wrap(<FilesPage />);
      await openUploadModal();
      expect(await screen.findByText(/Proxy upload/i)).toBeTruthy();
    },
    30_000,
  );

  it(
    "rejects an unknown extension before creating an upload intent",
    async () => {
      wrap(<FilesPage />);
      await chooseFile(new File(["x"], "bad.svg", { type: "image/svg+xml" }));
      const uploadButtons = screen.getAllByRole("button", { name: /Upload/i });
      fireEvent.click(uploadButtons[uploadButtons.length - 1]!);
      await waitFor(() => expect(api.createUploadUrl).not.toHaveBeenCalled());
    },
    30_000,
  );

  it(
    "sends the canonical MIME for a JPEG alias",
    async () => {
      wrap(<FilesPage />);
      await chooseFile(new File(["x"], "photo.jpeg", { type: "image/jpeg" }));
      const uploadButtons = screen.getAllByRole("button", { name: /Upload/i });
      fireEvent.click(uploadButtons[uploadButtons.length - 1]!);
      await waitFor(() =>
        expect(api.createUploadUrl).toHaveBeenCalledWith(
          expect.objectContaining({
            filename: "photo.jpeg",
            content_type: "image/jpeg",
            expected_size: 1,
            expected_sha256: "a".repeat(64),
          }),
        ),
      );
    },
    30_000,
  );

  it(
    "omits expected_sha256 when WebCrypto is unavailable",
    async () => {
      uploadHelpers.sha256Hex.mockResolvedValue(null);
      wrap(<FilesPage />);
      await chooseFile(new File(["x"], "photo.jpeg", { type: "image/jpeg" }));
      const uploadButtons = screen.getAllByRole("button", { name: /Upload/i });
      fireEvent.click(uploadButtons[uploadButtons.length - 1]!);
      await waitFor(() => expect(api.createUploadUrl).toHaveBeenCalled());
      const body = api.createUploadUrl.mock.calls[0]?.[0] as Record<string, unknown>;
      expect(body).toMatchObject({
        filename: "photo.jpeg",
        content_type: "image/jpeg",
        expected_size: 1,
      });
      expect(body).not.toHaveProperty("expected_sha256");
    },
    30_000,
  );

  it(
    "uses direct upload target headers and still completes",
    async () => {
      api.createUploadUrl.mockResolvedValue({
        intent_id: "intent-direct",
        delivery: "direct",
        method: "PUT",
        url: "https://cdn.example.com/objects/a?sig=1",
        key: "objects/a",
        expires_at: 1,
        headers: { "content-type": "image/jpeg", "x-amz-acl": "private" },
      });
      wrap(<FilesPage />);
      await chooseFile(new File(["x"], "photo.jpeg", { type: "image/jpeg" }));
      const uploadButtons = screen.getAllByRole("button", { name: /Upload/i });
      fireEvent.click(uploadButtons[uploadButtons.length - 1]!);
      await waitFor(() => expect(uploadHelpers.uploadWithProgress).toHaveBeenCalled());
      expect(uploadHelpers.uploadWithProgress).toHaveBeenCalledWith(
        {
          url: "https://cdn.example.com/objects/a?sig=1",
          method: "PUT",
          headers: { "content-type": "image/jpeg", "x-amz-acl": "private" },
        },
        expect.any(File),
        expect.any(Function),
      );
      await waitFor(() =>
        expect(api.completeUpload).toHaveBeenCalledWith("intent-direct"),
      );
    },
    30_000,
  );

  it(
    "does not complete after the XHR is aborted",
    async () => {
      uploadHelpers.uploadWithProgress.mockImplementation(() => ({
        promise: new Promise<void>((_resolve, reject) => {
          queueMicrotask(() => reject({ status: 0, aborted: true }));
        }),
        abort: vi.fn(),
      }));
      wrap(<FilesPage />);
      await chooseFile(new File(["x"], "photo.jpeg", { type: "image/jpeg" }));
      const uploadButtons = screen.getAllByRole("button", { name: /Upload/i });
      fireEvent.click(uploadButtons[uploadButtons.length - 1]!);
      await waitFor(() => expect(uploadHelpers.uploadWithProgress).toHaveBeenCalled());
      await waitFor(() => expect(api.createUploadUrl).toHaveBeenCalled());
      await waitFor(() =>
        expect(screen.getByText(/Upload cancelled|已取消上传/i)).toBeTruthy(),
      );
      expect(api.completeUpload).not.toHaveBeenCalled();
    },
    30_000,
  );

  it(
    "does not start the XHR when cancelled while creating the intent",
    async () => {
      let resolveCreate: (value: unknown) => void = () => undefined;
      api.createUploadUrl.mockReturnValue(
        new Promise((resolve) => {
          resolveCreate = resolve;
        }),
      );
      wrap(<FilesPage />);
      await chooseFile(new File(["x"], "photo.jpeg", { type: "image/jpeg" }));
      const uploadButtons = screen.getAllByRole("button", { name: /Upload/i });
      fireEvent.click(uploadButtons[uploadButtons.length - 1]!);
      await waitFor(() => expect(api.createUploadUrl).toHaveBeenCalled());
      const cancelButtons = screen.getAllByRole("button", {
        name: /Cancel upload/i,
      });
      fireEvent.click(cancelButtons[cancelButtons.length - 1]!);
      resolveCreate({
        intent_id: "intent-cancel",
        delivery: "api_proxy",
        method: "PUT",
        url: "/files/upload?token=x",
        key: "objects/a",
        expires_at: 1,
        headers: {},
      });
      await waitFor(() =>
        expect(uploadHelpers.uploadWithProgress).not.toHaveBeenCalled(),
      );
      expect(api.completeUpload).not.toHaveBeenCalled();
      await waitFor(() =>
        expect(screen.getByText(/Upload cancelled|已取消上传/i)).toBeTruthy(),
      );
    },
    30_000,
  );
});
