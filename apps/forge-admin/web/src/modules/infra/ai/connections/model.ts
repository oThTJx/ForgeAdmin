import type { AiRateLimitPolicy } from "../types";

export type ConnectionFormValues = {
  preset_id?: string | null;
  display_name: string;
  base_url: string;
  enabled: boolean;
};

export type ConnectionSave = ConnectionFormValues & { id: string; version?: number };

export type PolicyFormValues = Pick<
  AiRateLimitPolicy,
  "requests_per_minute" | "tokens_per_minute" | "max_concurrency"
>;

export type ProbeState = {
  ok: boolean;
  reason?: string;
};

/** Connection-scoped policy (provider / account style global limit). */
export function admissionPolicyId(connectionId: string): string {
  return `${connectionId}_rate`;
}

/** Deployment-scoped policy (per-model limit, Bailian-style). */
export function deploymentAdmissionPolicyId(deploymentId: string): string {
  return `deploy:${deploymentId}_rate`;
}
