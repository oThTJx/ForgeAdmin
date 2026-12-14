import type { AssistantEventKind, AssistantRunEvent } from "./types";

export type ParsedAssistantEvent = {
  runId: string;
  seq: number;
  kind: AssistantEventKind;
  payload: unknown;
};

export type EventStreamState = {
  lastSeq: number;
  seen: Set<number>;
  events: ParsedAssistantEvent[];
  gap: boolean;
  error: string | null;
};

export type SseFrame = {
  event: string;
  data: string;
  id: string | null;
  retry: number | null;
};

/** Wire kinds match `AssistantRunEventKind` serde `snake_case` tags. */
const KNOWN_KINDS = new Set<AssistantEventKind>([
  "run_started",
  "message_started",
  "message_interrupted",
  "message_restarted",
  "message_completed",
  "text_delta",
  "tool_call_started",
  "tool_result",
  "approval_required",
  "approval_decided",
  "run_finished",
  "run_cancelled",
  "run_failed",
]);

export function createEventStreamState(after = 0): EventStreamState {
  return {
    lastSeq: after,
    seen: new Set(),
    events: [],
    gap: false,
    error: null,
  };
}

/**
 * Parse one SSE frame (fields between blank lines). Handles `\r\n`, multi-line
 * `data:`, `id:`, `retry:`, and `:` comments.
 */
export function parseSseFrame(raw: string): SseFrame | null {
  const normalized = raw.replace(/\r\n/g, "\n").replace(/\r/g, "\n");
  let event = "message";
  const dataLines: string[] = [];
  let id: string | null = null;
  let retry: number | null = null;
  let sawField = false;
  for (const line of normalized.split("\n")) {
    if (line === "" || line.startsWith(":")) continue;
    sawField = true;
    const idx = line.indexOf(":");
    const field = idx === -1 ? line : line.slice(0, idx);
    let value = idx === -1 ? "" : line.slice(idx + 1);
    if (value.startsWith(" ")) value = value.slice(1);
    switch (field) {
      case "event":
        event = value;
        break;
      case "data":
        dataLines.push(value);
        break;
      case "id":
        id = value;
        break;
      case "retry": {
        const n = Number(value);
        if (Number.isFinite(n)) retry = n;
        break;
      }
      default:
        break;
    }
  }
  if (!sawField) return null;
  return {
    event,
    data: dataLines.join("\n"),
    id,
    retry,
  };
}

function normalizeKind(raw: unknown): AssistantEventKind | null {
  if (typeof raw === "string") {
    return KNOWN_KINDS.has(raw as AssistantEventKind)
      ? (raw as AssistantEventKind)
      : null;
  }
  if (raw && typeof raw === "object") {
    const obj = raw as { kind?: string };
    if (typeof obj.kind === "string" && KNOWN_KINDS.has(obj.kind as AssistantEventKind)) {
      return obj.kind as AssistantEventKind;
    }
  }
  return null;
}

export function parseAssistantEvent(
  raw: unknown,
  runIdFallback: string,
): ParsedAssistantEvent | { error: string } {
  if (!raw || typeof raw !== "object") {
    return { error: "event must be an object" };
  }
  const ev = raw as AssistantRunEvent & {
    kind?: { kind?: string; payload?: unknown } | string;
    payload?: unknown;
  };
  const seq = Number(ev.seq);
  if (!Number.isFinite(seq) || seq < 1) {
    return { error: "invalid event seq" };
  }
  const kind = normalizeKind(ev.kind);
  if (!kind) {
    return { error: "unknown event kind" };
  }
  const payload =
    typeof ev.kind === "object" && ev.kind && "payload" in ev.kind
      ? ev.kind.payload
      : ev.payload;
  return {
    runId: typeof ev.run_id === "string" ? ev.run_id : runIdFallback,
    seq,
    kind,
    payload,
  };
}

/** Merge a batch of events; marks `gap` when seq is not contiguous. */
export function ingestEventBatch(
  state: EventStreamState,
  runId: string,
  batch: unknown[],
): EventStreamState {
  const next: EventStreamState = {
    lastSeq: state.lastSeq,
    seen: new Set(state.seen),
    events: [...state.events],
    gap: state.gap,
    error: null,
  };
  const ordered = [...batch].sort((a, b) => {
    const sa = Number((a as { seq?: number })?.seq ?? 0);
    const sb = Number((b as { seq?: number })?.seq ?? 0);
    return sa - sb;
  });
  for (const raw of ordered) {
    const parsed = parseAssistantEvent(raw, runId);
    if ("error" in parsed) {
      next.error = parsed.error;
      return next;
    }
    if (next.seen.has(parsed.seq)) {
      continue;
    }
    if (parsed.seq > next.lastSeq + 1) {
      next.gap = true;
      return next;
    }
    if (parsed.seq <= next.lastSeq) {
      continue;
    }
    next.seen.add(parsed.seq);
    next.events.push(parsed);
    next.lastSeq = parsed.seq;
  }
  return next;
}

function defaultIsTerminal(kind: AssistantEventKind) {
  return (
    kind === "run_finished" ||
    kind === "run_cancelled" ||
    kind === "run_failed" ||
    kind === "approval_required"
  );
}

/**
 * Follow a run's durable event stream.
 * Prefers SSE (`Accept: text/event-stream`); falls back to JSON page polling.
 */
export type StreamTransportStatus = "sse" | "reconnecting" | "polling" | "ok";

export async function followAssistantEvents(opts: {
  runId: string;
  after?: number;
  load: (runId: string, after: number) => Promise<{ events: unknown[] }>;
  openSse?: (
    runId: string,
    after: number,
    signal?: AbortSignal,
  ) => Promise<Response>;
  signal?: AbortSignal;
  intervalMs?: number;
  isTerminal?: (kind: AssistantEventKind) => boolean;
  /**
   * Called as each event arrives, before the stream completes. Without it the
   * caller can only see the run after it finished, which is why the assistant
   * used to appear all at once.
   */
  onEvent?: (event: ParsedAssistantEvent) => void;
  /** Transport lifecycle for reconnect banners (SSE → polling fallback). */
  onTransport?: (status: StreamTransportStatus) => void;
}): Promise<EventStreamState> {
  const isTerminal = opts.isTerminal ?? defaultIsTerminal;
  let state = createEventStreamState(opts.after ?? 0);
  let sseFailed = false;
  if (opts.openSse) {
    try {
      opts.onTransport?.("sse");
      state = await consumeAssistantSse({
        runId: opts.runId,
        after: state.lastSeq,
        openSse: opts.openSse,
        signal: opts.signal,
        isTerminal,
        onEvent: opts.onEvent,
      });
      if (!state.error || state.events.some((e) => isTerminal(e.kind))) {
        opts.onTransport?.("ok");
        return state;
      }
      // Soft SSE error after partial progress — continue JSON from lastSeq.
      sseFailed = true;
    } catch {
      // SSE connect/read unavailable — continue with JSON pages from lastSeq.
      sseFailed = true;
    }
  }
  if (sseFailed) {
    opts.onTransport?.("reconnecting");
  }
  const interval = opts.intervalMs ?? 400;
  let announcedPolling = false;
  for (;;) {
    if (opts.signal?.aborted) {
      state = { ...state, error: "aborted" };
      return state;
    }
    if (!announcedPolling) {
      opts.onTransport?.("polling");
      announcedPolling = true;
    }
    const res = await opts.load(opts.runId, state.lastSeq);
    const before = state.events.length;
    state = ingestEventBatch(state, opts.runId, res.events ?? []);
    emitNewEvents(opts.onEvent, state, before);
    if (state.events.length > before) {
      opts.onTransport?.("ok");
    }
    if (state.error || state.gap) {
      return state;
    }
    const last = state.events[state.events.length - 1];
    if (last && isTerminal(last.kind)) {
      opts.onTransport?.("ok");
      return state;
    }
    await new Promise((r) => setTimeout(r, interval));
  }
}

/** Report events appended by the last ingest, in arrival order. */
function emitNewEvents(
  onEvent: ((event: ParsedAssistantEvent) => void) | undefined,
  state: EventStreamState,
  before: number,
): void {
  if (!onEvent || state.events.length <= before) return;
  for (const event of state.events.slice(before)) onEvent(event);
}

async function consumeAssistantSse(opts: {
  runId: string;
  after: number;
  openSse: (
    runId: string,
    after: number,
    signal?: AbortSignal,
  ) => Promise<Response>;
  signal?: AbortSignal;
  isTerminal: (kind: AssistantEventKind) => boolean;
  onEvent?: (event: ParsedAssistantEvent) => void;
}): Promise<EventStreamState> {
  let state = createEventStreamState(opts.after);
  const res = await opts.openSse(opts.runId, opts.after, opts.signal);
  if (!res.ok || !res.body) {
    throw new Error(`sse http ${res.status}`);
  }
  const reader = res.body.getReader();
  const decoder = new TextDecoder();
  let buffer = "";
  for (;;) {
    if (opts.signal?.aborted) {
      return { ...state, error: "aborted" };
    }
    const { done, value } = await reader.read();
    if (done) break;
    buffer += decoder.decode(value, { stream: true });
    buffer = buffer.replace(/\r\n/g, "\n").replace(/\r/g, "\n");
    const chunks = buffer.split("\n\n");
    buffer = chunks.pop() ?? "";
    for (const chunk of chunks) {
      const frame = parseSseFrame(chunk);
      if (!frame) continue;
      if (frame.event === "gap") {
        return { ...state, gap: true };
      }
      if (frame.event === "error") {
        let detail = frame.data || "sse error";
        try {
          const parsed = JSON.parse(detail) as { message?: string; code?: string };
          detail = parsed.message || parsed.code || detail;
        } catch {
          // Non-JSON error payloads are already human-readable.
        }
        return { ...state, error: detail };
      }
      if (frame.event !== "assistant" || !frame.data) continue;
      let parsed: unknown;
      try {
        parsed = JSON.parse(frame.data);
      } catch {
        return { ...state, error: "invalid sse json" };
      }
      if (
        parsed &&
        typeof parsed === "object" &&
        !("seq" in (parsed as object)) &&
        frame.id
      ) {
        const seq = Number(frame.id);
        if (Number.isFinite(seq)) {
          parsed = { ...(parsed as object), seq };
        }
      }
      const before = state.events.length;
      state = ingestEventBatch(state, opts.runId, [parsed]);
      emitNewEvents(opts.onEvent, state, before);
      if (state.error || state.gap) return state;
      const last = state.events[state.events.length - 1];
      if (last && opts.isTerminal(last.kind)) return state;
    }
  }
  return state;
}
