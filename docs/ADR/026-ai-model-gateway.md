# ADR-026: Unified AI model gateway

**Status:** Accepted  
**Date:** 2026-12-09  
**Depends on:** ADR-021, ADR-022, ADR-025  
**Spec:** [`docs/superpowers/specs/2026-12-09-unified-ai-model-gateway-design.md`](../superpowers/specs/2026-12-09-unified-ai-model-gateway-design.md)

## Context

Forge already routes assistant calls by a closed `Purpose` enum through a single
OpenAI Chat Completions-compatible path. That is not enough for multi-vendor
protocols (Chat Completions, Responses, Anthropic Messages), multi-key pools,
extensible product use cases, versioned prompts, multimodal operations, or an
auditable invocation ledger owned by Forge.

External proxies (LiteLLM/Portkey) can transport calls, but they must not become
Forge's authority for RouteKey, prompts, budgets, secrets, or audit.

## Decision

1. **Forge-internal gateway.** All product AI calls go through
   `forge-module-ai-api::AiGateway` (`invoke` / `stream` / `open_realtime` /
   `poll_media`). Forge does not ship a public OpenAI-compatible proxy.
2. **`RouteKey` replaces closed `Purpose`.** Business use cases are runtime
   configuration; adding a project route must not change core enums.
3. **Compiled Adapter SPI.** Protocol/vendor differences are compile-time
   adapters registered into `forge-model`. No dynamic plugins or Extension
   loading.
4. **Versioned Provider Presets.** Common vendors are data presets (base URL,
   auth, endpoints, param aliases, rate-limit headers). Special media APIs get
   new adapters.
5. **Multi-credential connections.** One connection owns a credential pool with
   priority/weight/cooldown; secrets only via `platform.secrets` / `SecretStore`.
6. **Shared hard-budget ledger.** Tenant/route cost and quota are PostgreSQL
   authority. In-process admission is per-process RPM/TPM/concurrency only.
7. **Optional first-class Module.** `forge.module.ai` owns menus, permissions,
   migrations, Admin HTTP, and control-plane tables via Contributions. Host only
   wires typed services.
8. **Media/realtime lifecycle.** Async media uses `poll_media`; realtime uses
   `open_realtime(RealtimeInvocation)` — not fake request/response shapes.
9. **No product compatibility shim.** Development cutover deletes the old
   `Purpose` / policy JSON path; dual-read is forbidden.

## Consequences

- `forge-module-ai-api` is the only cross-module AI dependency.
- Assistant (`forge.module.assistant`), Runs, and business modules call
  RouteKeys; they never name upstream models. Assistant is a first-class Module
  compiled with `module-assistant` and Profile-enabled; it depends on AI via
  descriptor + seam `ai.model_gateway`. Host only supplies typed
  `AssistantRuntimeSlot` + `SharedAiGateway` (no `NoopAiGateway` on this path).
- Integrations keeps vault/secret implementation but loses AI policy ownership.
- Distributed rate-limit sidecars may implement `AdmissionController` later;
  unimplemented backends are not configured and do not silently fall back.
