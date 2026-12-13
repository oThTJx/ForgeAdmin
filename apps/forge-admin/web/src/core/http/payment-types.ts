/** Typed payment / integration-admin wire contracts. */

export type PaymentProvider = "wechat" | "alipay" | string;

export type PaymentApplicationRow = {
  id: string;
  tenant_id: string;
  connection_id: string;
  provider: PaymentProvider;
  app_type: string;
  app_id: string;
  display_name: string;
  enabled: boolean;
  config_version: number;
};

export type PaymentMerchantRow = {
  id: string;
  tenant_id: string;
  connection_id: string;
  provider: PaymentProvider;
  merchant_id: string;
  display_name: string;
  enabled: boolean;
  config_version: number;
};

export type PaymentTrustKeyRow = {
  id: string;
  provider: PaymentProvider;
  scope: string;
  scope_id?: string | null;
  key_id: string;
  secret_ref: string;
  valid_from_unix: number;
  valid_until_unix?: number | null;
  enabled: boolean;
};

export type PaymentBindingRow = {
  id: string;
  tenant_id: string;
  public_id: string;
  application_id: string;
  merchant_credential_id: string;
  enabled: boolean;
};

export type PaymentMethodRow = {
  id: string;
  tenant_id: string;
  binding_id: string;
  provider: PaymentProvider;
  scene: string;
  display_name: string;
  allowed_return_urls: string[];
  enabled: boolean;
  config_version: number;
};

export type PaymentAttemptRow = {
  id: string;
  tenant_id: string;
  method_id: string;
  provider: PaymentProvider;
  scene: string;
  binding_id: string;
  application_id: string;
  merchant_credential_id: string;
  merchant_key_version_id: string;
  config_version: number;
  source: string;
  payable_id: string;
  out_trade_no: string;
  amount_minor: number;
  currency: string;
  status: string;
  idempotency_key: string;
  request_sha256: string;
  provider_trade_no?: string | null;
  client_action_json?: unknown;
  failure_code?: string | null;
  failure_message?: string | null;
  expires_at_unix?: number | null;
  paid_at_unix?: number | null;
  created_at_unix: number;
  updated_at_unix: number;
};

export type PaymentAttemptDetail = {
  id: string;
  method_id: string;
  binding_id: string;
  scene: string;
  application_id: string;
  merchant_credential_id: string;
  source: string;
  payable_id: string;
  out_trade_no: string;
  provider_trade_no?: string | null;
  amount_minor: number;
  currency: string;
  status: string;
  action?: unknown;
  failure_code?: string | null;
  failure_message?: string | null;
  expires_at_unix?: number | null;
  paid_at_unix?: number | null;
  created_at_unix: number;
  updated_at_unix: number;
  config_version: number;
  merchant_key_version_id: string;
};

export type PaymentNotificationRow = {
  id: string;
  tenant_id: string;
  binding_id: string;
  attempt_id?: string | null;
  provider_event_id: string;
  event_type: string;
  payload_sha256: string;
  sanitized_payload_json?: unknown;
  status: string;
  error_code?: string | null;
  error_message?: string | null;
  verified_at_unix?: number | null;
  processed_at_unix?: number | null;
  created_at_unix: number;
};

export type PaymentRefundRow = {
  id: string;
  tenant_id: string;
  attempt_id: string;
  out_refund_no: string;
  amount_minor: number;
  currency: string;
  status: string;
  provider_refund_id?: string | null;
  idempotency_key: string;
  request_sha256: string;
  failure_code?: string | null;
  failure_message?: string | null;
  created_at_unix: number;
  updated_at_unix: number;
};

export type ApplyStatus = {
  status: "applied" | "apply_error";
  generation?: number;
  verification_state?: unknown;
  code?: string;
  message?: string;
};

export type ApplyResponse<T> = {
  data: T;
  apply_status?: ApplyStatus;
};

export type PaymentApplicationInput = {
  provider: PaymentProvider;
  app_type: string;
  app_id: string;
  display_name: string;
  enabled: boolean;
  secrets: Record<string, string>;
};

export type PaymentMerchantInput = {
  provider: PaymentProvider;
  merchant_id: string;
  display_name: string;
  enabled: boolean;
  secrets: Record<string, string>;
};

export type PaymentTrustKeyInput = {
  provider: PaymentProvider;
  scope: string;
  scope_id?: string | null;
  key_id: string;
  secret_ref: string;
  valid_from_unix: number;
  valid_until_unix?: number | null;
  enabled: boolean;
};

export type PaymentBindingInput = {
  public_id: string;
  application_id: string;
  merchant_credential_id: string;
  enabled: boolean;
};

export type PaymentMethodInput = {
  binding_id: string;
  provider: PaymentProvider;
  scene: string;
  display_name: string;
  allowed_return_urls: string[];
  enabled: boolean;
};
