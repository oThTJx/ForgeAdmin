// Hand-maintained OpenAPI schema mirror for the product host.
// Prefer regenerating when the API is up: `npm run types:api`
// Source: forge-admin OpenAPI components.schemas

export interface LoginRequest {
  username: string;
  password: string;
  entry?: string;
  captcha_id?: string;
  captcha_code?: string;
}

export interface LoginResponse {
  token?: string;
  expires_at?: number | null;
}

export interface ListEnvelope<T = unknown> {
  data: T[];
  total: number;
}

export interface RecordEnvelope<T = Record<string, unknown>> {
  data: T;
}

export interface MenuTree {
  data: unknown[];
}

export interface FileUploadRequest {
  filename: string;
  content_base64: string;
}

export interface XlsxImportRequest {
  content_base64: string;
}

export interface ErrorEnvelope {
  error: string;
  code?: string;
  message?: string;
}
