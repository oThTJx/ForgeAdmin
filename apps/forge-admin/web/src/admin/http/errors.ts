export type ErrorEnvelope = {
  code?: string;
  error?: string;
  message?: string;
  details?: unknown;
};

export class AdminApiError extends Error {
  readonly status: number;
  readonly code?: string;
  readonly payload?: ErrorEnvelope;

  constructor(
    message: string,
    status: number,
    code?: string,
    payload?: ErrorEnvelope,
  ) {
    super(message);
    this.name = "AdminApiError";
    this.status = status;
    this.code = code;
    this.payload = payload;
  }
}

export function mapErrorEnvelope(
  status: number,
  text: string,
  translate?: (key: string, fallback?: string) => string,
): AdminApiError {
  let payload: ErrorEnvelope | undefined;
  try {
    payload = text ? (JSON.parse(text) as ErrorEnvelope) : undefined;
  } catch {
    payload = undefined;
  }
  const code = payload?.code;
  const serverMessage = payload?.error ?? payload?.message;
  const message =
    (code && translate?.(`errors.${code}`, serverMessage)) ||
    serverMessage ||
    text ||
    `HTTP ${status}`;
  return new AdminApiError(message, status, code, payload);
}
