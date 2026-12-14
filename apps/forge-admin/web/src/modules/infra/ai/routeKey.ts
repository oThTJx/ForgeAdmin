/** Client-side RouteKey rules — mirrors forge_module_ai_api::RouteKey::parse. */

import { slugifyId } from "./presets";
import type { AiParameterOverrides } from "./types";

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

/**
 * Stable RouteKey from display name.
 * RouteKey needs ≥2 dotted segments, so keys are `platform.{slug}`.
 */
export function nextRouteKey(
  displayName: string,
  existingKeys: ReadonlySet<string>,
  seed = "route",
): string {
  const slug = slugifyId(displayName) || slugifyId(seed);
  const base = `platform.${slug}`;
  if (!existingKeys.has(base)) return base;
  let n = 2;
  while (existingKeys.has(`platform.${slug}_${n}`)) n += 1;
  return `platform.${slug}_${n}`;
}

export type RouteTargetDraft = {
  deployment_id: string;
  enabled: boolean;
  /** Per-target overrides; preserved on edit, not edited inline yet. */
  param_overrides?: AiParameterOverrides;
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

/** Deployments eligible for a Route Operation; keeps currently selected mismatches visible. */
export function deploymentsForOperation<
  T extends { id: string; operation: string },
>(models: T[], operation: string, selectedIds: readonly string[] = []): T[] {
  const selected = new Set(selectedIds.filter(Boolean));
  const matched = models.filter((model) => model.operation === operation);
  const extras = models.filter(
    (model) => selected.has(model.id) && model.operation !== operation,
  );
  if (extras.length === 0) return matched;
  const seen = new Set(matched.map((model) => model.id));
  const merged = matched.slice();
  for (const model of extras) {
    if (seen.has(model.id)) continue;
    seen.add(model.id);
    merged.push(model);
  }
  return merged;
}

/** Drop targets whose deployment Operation no longer matches the Route. */
export function pruneTargetsForOperation<
  T extends { deployment_id: string },
  M extends { id: string; operation: string },
>(targets: T[], models: M[], operation: string): T[] {
  const byId = new Map(models.map((model) => [model.id, model]));
  return targets.filter((target) => {
    if (!target.deployment_id) return true;
    const model = byId.get(target.deployment_id);
    return !model || model.operation === operation;
  });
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
