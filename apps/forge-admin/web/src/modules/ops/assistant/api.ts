import { adminApi, API_URL } from "@/runtime/forge-client";
import type {
  AssistantConversationListResponse,
  AssistantConversationResponse,
  AssistantPageContext,
  AssistantRunSummary,
  AssistantTurnResponse,
} from "./types";

export async function listAssistantConversations(query?: {
  pageSize?: number;
  before?: number;
}): Promise<AssistantConversationListResponse> {
  return adminApi.assistant.listConversations(query);
}

export async function renameAssistantConversation(
  conversationId: string,
  summary: string,
) {
  return adminApi.assistant.renameConversation(conversationId, summary);
}

export async function deleteAssistantConversation(conversationId: string) {
  return adminApi.assistant.deleteConversation(conversationId);
}

export async function startAssistantTurn(
  conversationId: string,
  message: string,
  context?: AssistantPageContext,
): Promise<AssistantTurnResponse> {
  return adminApi.assistant.startTurn(conversationId, { message, context });
}

export async function regenerateAssistantConversation(
  conversationId: string,
): Promise<AssistantTurnResponse> {
  return adminApi.assistant.regenerateConversation(conversationId);
}

export async function loadAssistantConversation(
  conversationId: string,
): Promise<AssistantConversationResponse> {
  return adminApi.assistant.getConversation(conversationId);
}

export async function loadAssistantEvents(runId: string, after = 0) {
  return adminApi.assistant.listEvents(runId, after);
}

export async function loadAssistantRunSummary(
  runId: string,
): Promise<AssistantRunSummary> {
  return adminApi.assistant.getRun(runId);
}

export async function loadAssistantFeedback(runId: string) {
  return adminApi.assistant.getFeedback(runId);
}

export async function submitAssistantFeedback(
  runId: string,
  rating: 1 | -1,
  comment?: string,
) {
  return adminApi.assistant.submitFeedback(runId, { rating, comment });
}

/** Open durable event SSE (`Accept: text/event-stream`). */
export async function openAssistantEventSse(
  runId: string,
  after = 0,
  signal?: AbortSignal,
): Promise<Response> {
  const url = `${API_URL}/admin/assistant/runs/${encodeURIComponent(runId)}/events?after=${after}`;
  return fetch(url, {
    method: "GET",
    credentials: "include",
    headers: { Accept: "text/event-stream" },
    signal,
  });
}

export async function submitAssistantApproval(
  runId: string,
  toolCallKey: string,
  decision: "approve" | "reject",
  reason?: string,
) {
  return adminApi.assistant.approve(runId, { tool_call_key: toolCallKey, decision, reason });
}

export async function cancelAssistantRun(runId: string) {
  return adminApi.assistant.cancel(runId);
}
