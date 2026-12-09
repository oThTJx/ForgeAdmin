import type { AiInvocationView, AiUsageBucket } from "./types";

/**
 * Aggregate usage from invocation-level totals only.
 * Attempt rows must never be summed on top (would double-count).
 */
export function aggregateUsageFromInvocations(
  invocations: AiInvocationView[],
  groupBy: "route" | "model" | "provider" | "day",
): AiUsageBucket[] {
  const map = new Map<string, AiUsageBucket>();
  for (const inv of invocations) {
    // Intentionally ignore inv.attempts[*].usage if ever present.
    const group =
      groupBy === "route"
        ? inv.route
        : groupBy === "model"
          ? inv.deployment_id || "unknown"
          : groupBy === "provider"
            ? inv.provider || "unknown"
            : (inv.created_at ?? "").slice(0, 10) || "unknown";
    const key = group;
    const prev = map.get(key) ?? {
      key,
      group,
      day: groupBy === "day" ? group : undefined,
      route: groupBy === "route" ? group : inv.route,
      model: groupBy === "model" ? group : inv.deployment_id ?? undefined,
      provider: groupBy === "provider" ? group : inv.provider ?? undefined,
      invocations: 0,
      input_tokens: 0,
      output_tokens: 0,
      cost_micros: 0,
      media_units: 0,
    };
    prev.invocations += 1;
    prev.input_tokens += inv.usage?.input_tokens ?? 0;
    prev.output_tokens += inv.usage?.output_tokens ?? 0;
    prev.cost_micros += inv.usage?.cost_micros ?? 0;
    map.set(key, prev);
  }
  return [...map.values()].sort((a, b) => a.key.localeCompare(b.key));
}

export function containsSecretMaterial(payload: unknown): boolean {
  const encoded = JSON.stringify(payload ?? {});
  return (
    encoded.includes("sk-") ||
    /"authorization"\s*:/i.test(encoded) ||
    /"api[_-]?key"\s*:\s*"[^"]+"/i.test(encoded) ||
    /"x-api-key"\s*:/i.test(encoded) ||
    /"provider_headers"\s*:/i.test(encoded)
  );
}
