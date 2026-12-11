export type AssistantRunStatus =
  | "running"
  | "awaiting_model"
  | "awaiting_tools"
  | "awaiting_approval"
  | "outcome_unknown"
  | "done"
  | "failed"
  | "cancelled";

export type AssistantTurnResponse = {
  conversation_id: string;
  run_id: string;
  status: AssistantRunStatus | string;
};

export type AssistantConversationResponse = {
  conversation_id: string;
  summary: string;
  active_run_id: string | null;
  active_run_status: AssistantRunStatus | string | null;
  messages: Array<{
    message_seq: number;
    role: string;
    payload: unknown;
    run_id?: string | null;
  }>;
};

export type AssistantThreadSummary = {
  conversation_id: string;
  summary: string;
  updated_at_unix: number;
  message_count: number;
  active_run_id: string | null;
  active_run_status: AssistantRunStatus | string | null;
};

export type AssistantConversationListResponse = {
  items: AssistantThreadSummary[];
  next_before: number | null;
};

export type AssistantPageContext = {
  route: string;
  resource_id?: string | null;
  record_id?: string | null;
  filters?: Record<string, string>;
  selection?: string | null;
};

export type AssistantEventKind =
  | "run_started"
  | "message_started"
  | "message_interrupted"
  | "message_restarted"
  | "message_completed"
  | "text_delta"
  | "tool_call_started"
  | "tool_result"
  | "approval_required"
  | "approval_decided"
  | "run_finished"
  | "run_cancelled"
  | "run_failed";

export type AssistantRunEvent = {
  run_id: string;
  seq: number;
  kind: { kind: AssistantEventKind; payload?: unknown } | AssistantEventKind;
  at_unix?: number;
};

export type AssistantCitation = {
  path: string;
  version: string;
  heading?: string | null;
  char_offset: number;
  snippet: string;
};

export type ToolResultPayload = {
  tool: string;
  status: "ok" | "failed" | string;
  summary: string;
  citations: AssistantCitation[];
};

export type ToolTimelineItem = {
  toolCallKey: string;
  tool: string;
  status: string;
  summary: string;
  argumentsPreview?: unknown;
  decision?: "approve" | "reject" | null;
  citations: AssistantCitation[];
};

export type AssistantTokenUsage = {
  input_tokens: number;
  output_tokens: number;
};

export type AssistantRunSummary = {
  run_id: string;
  status: AssistantRunStatus | string;
  usage: AssistantTokenUsage | null;
  model: string | null;
  route: string | null;
  prompt_version: string | null;
  latency_ms: number | null;
  cost_micros: number | null;
};
