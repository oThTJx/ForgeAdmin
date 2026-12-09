import { describe, expect, it } from "vitest";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import {
  fieldVisible,
  fieldRequired,
  orderProviders,
  resolveUploadTarget,
  backendIdentityChanged,
  type ProviderCard,
} from "../../src/admin/modules/integrations/model";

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
      }),
    ).toBe("/api/files/upload?token=abc");
  });

  it("file_upload_rejects_unknown_delivery", () => {
    expect(() =>
      resolveUploadTarget("/api", {
        delivery: "direct",
        url: "https://s3.example.com/bucket/key",
      }),
    ).toThrow("unsupported upload delivery");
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
      resolve(process.cwd(), "src/pages/files.tsx"),
      "utf8",
    );
    expect(source).not.toContain("fileToBase64");
    expect(source).not.toContain("uploadFile(");
  });
});
