/** Client-side RouteKey rules — mirrors forge_module_ai_api::RouteKey::parse. */

export type RouteKeyErrorCode =
  | "empty"
  | "empty_segment"
  | "invalid_segment"
  | "too_few_segments";

export function parseRouteKey(raw: string): { ok: true; key: string } | { ok: false; code: RouteKeyErrorCode } {
  if (!raw) return { ok: false, code: "empty" };
  const parts = raw.split(".");
  if (parts.length < 2) return { ok: false, code: "too_few_segments" };
  for (const part of parts) {
    if (!part) return { ok: false, code: "empty_segment" };
    const first = part[0];
    if (first < "a" || first > "z") return { ok: false, code: "invalid_segment" };
    for (let i = 1; i < part.length; i += 1) {
      const c = part[i];
      const ok =
        (c >= "a" && c <= "z") ||
        (c >= "0" && c <= "9") ||
        c === "_";
      if (!ok) return { ok: false, code: "invalid_segment" };
    }
  }
  return { ok: true, key: raw };
}

export type RouteTargetDraft = {
  deployment_id: string;
  enabled: boolean;
};

export function validateRouteTargets(
  targets: RouteTargetDraft[],
): { ok: true } | { ok: false; reason: "duplicate" | "all_disabled" | "empty" } {
  if (targets.length === 0) return { ok: false, reason: "empty" };
  const seen = new Set<string>();
  for (const t of targets) {
    if (seen.has(t.deployment_id)) return { ok: false, reason: "duplicate" };
    seen.add(t.deployment_id);
  }
  if (!targets.some((t) => t.enabled)) return { ok: false, reason: "all_disabled" };
  return { ok: true };
}

export function moveTarget<T>(items: T[], index: number, direction: -1 | 1): T[] {
  const next = index + direction;
  if (next < 0 || next >= items.length) return items;
  const copy = items.slice();
  const tmp = copy[index];
  copy[index] = copy[next];
  copy[next] = tmp;
  return copy;
}

/** Classify resolve preview failures for operator UX. */
export type ResolveFailureKind = "capability" | "credential_cooldown" | "other";

export function classifyResolveFailure(message: string): ResolveFailureKind {
  const lower = message.toLowerCase();
  if (
    lower.includes("cooldown") ||
    lower.includes("cooling") ||
    lower.includes("credential") ||
    lower.includes("rate limit")
  ) {
    return "credential_cooldown";
  }
  if (
    lower.includes("no eligible") ||
    lower.includes("capability") ||
    lower.includes("requirements") ||
    lower.includes("kind mismatch")
  ) {
    return "capability";
  }
  return "other";
}
