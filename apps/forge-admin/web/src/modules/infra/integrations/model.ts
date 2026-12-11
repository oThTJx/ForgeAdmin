export type LocalizedText = {
  "zh-CN"?: string;
  "en-US"?: string;
};

export type ProviderField = {
  key: string;
  label: LocalizedText;
  control: string;
  required: boolean;
  secret: boolean;
  /** Full-row span in the two-column settings grid. */
  wide?: boolean;
  options: string[];
  placeholder: LocalizedText;
  help: LocalizedText;
  default_value?: string | null;
  visible_when?: {
    key: string;
    equals: string | boolean;
  } | null;
  required_when?: {
    key: string;
    equals: string | boolean;
  } | null;
};

export type ProviderConnection = {
  enabled: boolean;
  config: Record<string, unknown>;
  status: string;
  source: string;
  secrets_configured: string[];
  last_probe_at?: string | null;
  last_probe_error?: string | null;
  last_secret_rotated_at?: string | null;
};

export type ProviderFormValues = Record<
  string,
  string | number | boolean | undefined
>;

export type ProviderCard = {
  provider_key: string;
  kind: string;
  title: LocalizedText;
  description?: LocalizedText;
  probe_mode?: "delivery" | "connectivity" | "validation" | string;
  secret_fields: string[];
  config_fields: string[];
  fields?: ProviderField[];
  connection?: ProviderConnection | null;
};

export type ProviderStateKey =
  | "unset"
  | "standby"
  | "pending"
  | "verified"
  | "validated"
  | "attention"
  | "error";

/** Email / SMS / storage keep one live default; payment & channel may all stay on. */
export function isExclusiveDefaultKind(kind: string): boolean {
  return kind === "email" || kind === "sms" || kind === "storage";
}

export function orderProviders(
  kind: string,
  providers: ProviderCard[],
): ProviderCard[] {
  if (kind !== "storage") return providers;
  const rank = (providerKey: string) =>
    providerKey === "local" ? 0 : providerKey === "s3" ? 1 : 2;
  return [...providers].sort(
    (left, right) => rank(left.provider_key) - rank(right.provider_key),
  );
}

export function fieldVisible(
  field: ProviderField,
  values: Record<string, unknown>,
): boolean {
  if (!field.visible_when) return true;
  const current = values[field.visible_when.key];
  return String(current) === String(field.visible_when.equals);
}

export function fieldRequired(
  field: ProviderField,
  values: Record<string, unknown>,
): boolean {
  if (field.required) return true;
  if (!field.required_when) return false;
  return (
    String(values[field.required_when.key]) ===
    String(field.required_when.equals)
  );
}

export function resolveUploadTarget(
  apiBaseUrl: string,
  upload: {
    delivery: string;
    url: string;
    method?: string;
    headers?: Record<string, string>;
  },
): { url: string; method: string; headers: Record<string, string> } {
  const headers = { ...(upload.headers ?? {}) };
  const method = upload.method ?? "PUT";
  if (upload.delivery === "direct") {
    return { url: upload.url, method, headers };
  }
  if (upload.delivery === "api_proxy") {
    const base = apiBaseUrl.replace(/\/$/, "");
    const path = upload.url.startsWith("/") ? upload.url : `/${upload.url}`;
    return { url: `${base}${path}`, method, headers };
  }
  throw new Error(`unsupported upload delivery: ${upload.delivery}`);
}

export function backendIdentityChanged(
  provider: ProviderCard,
  values: Record<string, unknown>,
): boolean {
  const before = provider.connection?.config;
  if (!before) return false;
  const identityKeys =
    provider.kind === "storage" && provider.provider_key === "s3"
      ? ["bucket", "region", "endpoint", "prefix", "addressing_style"]
      : [];
  return identityKeys.some((key) => {
    const oldValue = before[key] ?? "";
    const nextValue = values[key] ?? "";
    return String(oldValue).trim() !== String(nextValue).trim();
  });
}

export function localize(
  text: LocalizedText | undefined,
  language: string | undefined,
  fallback: string,
): string {
  if (!text) return fallback;
  return language?.startsWith("zh")
    ? text["zh-CN"] || fallback
    : text["en-US"] || text["zh-CN"] || fallback;
}

export function initialProviderValues(
  provider: ProviderCard,
): ProviderFormValues {
  const values: ProviderFormValues = {
    enabled: provider.connection?.enabled ?? false,
    ...(provider.connection?.config as ProviderFormValues | undefined),
  };
  for (const field of provider.fields ?? []) {
    if (field.secret || values[field.key] !== undefined || field.default_value == null) {
      continue;
    }
    values[field.key] =
      field.control === "number"
        ? String(field.default_value)
        : field.control === "switch"
          ? field.default_value === "true"
          : field.default_value;
  }
  return values;
}

export function buildProviderPayload(
  provider: ProviderCard,
  values: Record<string, unknown>,
  clearedSecrets: ReadonlySet<string>,
): {
  enabled: boolean;
  config: Record<string, unknown>;
  secrets: Record<string, string>;
} {
  const config: Record<string, unknown> = {};
  const secrets: Record<string, string> = {};
  for (const field of provider.fields ?? []) {
    if (!fieldVisible(field, values)) continue;
    const value = values[field.key];
    if (field.secret) {
      if (clearedSecrets.has(field.key)) {
        secrets[field.key] = "";
      } else if (typeof value === "string" && value.trim()) {
        secrets[field.key] = value.trim();
      }
      continue;
    }
    if (value === undefined || value === null || value === "") continue;
    if (field.control === "number") {
      const parsed = Number(value);
      if (Number.isFinite(parsed)) config[field.key] = parsed;
    } else if (field.control === "switch") {
      config[field.key] = Boolean(value);
    } else if (typeof value === "string") {
      const trimmed = value.trim();
      if (trimmed) config[field.key] = trimmed;
    } else {
      config[field.key] = value;
    }
  }
  return {
    enabled: Boolean(values.enabled),
    config,
    secrets,
  };
}

export function providerState(provider: ProviderCard): {
  key: ProviderStateKey;
  labelKey: string;
  tone: "default" | "success" | "warning" | "error" | "processing";
} {
  const connection = provider.connection;
  if (!connection) {
    return {
      key: "unset",
      labelKey: "integrations.state.unset",
      tone: "default",
    };
  }
  if (connection.status === "apply_error") {
    return {
      key: "error",
      labelKey: "integrations.state.applyError",
      tone: "error",
    };
  }
  if (!connection.enabled) {
    return {
      key: "standby",
      labelKey: isExclusiveDefaultKind(provider.kind)
        ? "integrations.state.standby"
        : "integrations.state.disabled",
      tone: "default",
    };
  }
  if (connection.last_probe_error) {
    return {
      key: "attention",
      labelKey: "integrations.state.attention",
      tone: "error",
    };
  }
  if (connection.last_probe_at) {
    if (provider.probe_mode === "validation") {
      return {
        key: "validated",
        labelKey: "integrations.state.validated",
        tone: "warning",
      };
    }
    return {
      key: "verified",
      labelKey: "integrations.state.verified",
      tone: "success",
    };
  }
  return {
    key: "pending",
    labelKey: "integrations.state.pending",
    tone: "warning",
  };
}
