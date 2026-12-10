import { describe, expect, it } from "vitest";
import {
  buildProviderPayload,
  initialProviderValues,
  providerState,
  type ProviderCard,
} from "../../src/modules/infra/integrations/model";

const provider: ProviderCard = {
  provider_key: "smtp",
  kind: "email",
  title: { "zh-CN": "SMTP 邮件", "en-US": "SMTP email" },
  description: { "zh-CN": "邮件投递", "en-US": "Email delivery" },
  probe_mode: "delivery",
  secret_fields: ["password"],
  config_fields: ["host", "port", "tls", "from"],
  fields: [
    {
      key: "host",
      label: { "zh-CN": "SMTP 服务器", "en-US": "SMTP host" },
      control: "text",
      required: true,
      secret: false,
      options: [],
      placeholder: { "zh-CN": "", "en-US": "" },
      help: { "zh-CN": "", "en-US": "" },
      default_value: null,
    },
    {
      key: "port",
      label: { "zh-CN": "端口", "en-US": "Port" },
      control: "number",
      required: true,
      secret: false,
      options: [],
      placeholder: { "zh-CN": "", "en-US": "" },
      help: { "zh-CN": "", "en-US": "" },
      default_value: "587",
    },
    {
      key: "tls",
      label: { "zh-CN": "加密方式", "en-US": "TLS mode" },
      control: "select",
      required: true,
      secret: false,
      options: ["starttls", "ssl", "none"],
      placeholder: { "zh-CN": "", "en-US": "" },
      help: { "zh-CN": "", "en-US": "" },
      default_value: "starttls",
    },
    {
      key: "from",
      label: { "zh-CN": "发件人", "en-US": "From" },
      control: "email",
      required: true,
      secret: false,
      options: [],
      placeholder: { "zh-CN": "", "en-US": "" },
      help: { "zh-CN": "", "en-US": "" },
      default_value: null,
    },
    {
      key: "password",
      label: { "zh-CN": "密码", "en-US": "Password" },
      control: "password",
      required: false,
      secret: true,
      options: [],
      placeholder: { "zh-CN": "", "en-US": "" },
      help: { "zh-CN": "", "en-US": "" },
      default_value: null,
    },
  ],
  connection: null,
};

describe("integrations model", () => {
  it("fills catalog defaults without inventing secret values", () => {
    const values = initialProviderValues(provider);
    expect(values.port).toBe("587");
    expect(values.tls).toBe("starttls");
    expect(values.password).toBeUndefined();
  });

  it("builds typed config and omits untouched secrets", () => {
    const payload = buildProviderPayload(
      provider,
      {
        enabled: true,
        host: "smtp.example.com",
        port: "465",
        tls: "ssl",
        from: "noreply@example.com",
        password: "",
      },
      new Set(),
    );
    expect(payload.config).toEqual({
      host: "smtp.example.com",
      port: 465,
      tls: "ssl",
      from: "noreply@example.com",
    });
    expect(payload.secrets).toEqual({});
  });

  it("marks an enabled but untested provider as pending verification", () => {
    const state = providerState({
      ...provider,
      connection: {
        enabled: true,
        config: {},
        status: "applied",
        source: "db",
        secrets_configured: ["password"],
      },
    });
    expect(state.key).toBe("pending");
  });

  it("does not claim connectivity for validation-only providers", () => {
    const state = providerState({
      ...provider,
      kind: "payment",
      provider_key: "wechat_pay",
      probe_mode: "validation",
      connection: {
        enabled: true,
        config: {},
        status: "ok",
        source: "db",
        secrets_configured: ["private_key"],
        last_probe_at: "2026-12-09T10:00:00Z",
      },
    });
    expect(state.key).toBe("validated");
  });

});
