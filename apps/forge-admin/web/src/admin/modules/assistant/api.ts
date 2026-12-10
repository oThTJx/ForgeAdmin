import { adminApi, API_URL } from "@/runtime/forge-client";
import type {
  AssistantConversationResponse,
  AssistantPageContext,
  AssistantTurnResponse,
} from "./types";

export async function startAssistantTurn(
  conversationId: string,
  message: string,
  context?: AssistantPageContext,
): Promise<AssistantTurnResponse> {
  return adminApi.assistant.startTurn(conversationId, { message, context });
}

export async function loadAssistantConversation(
  conversationId: string,
): Promise<AssistantConversationResponse> {
  return adminApi.assistant.getConversation(conversationId);
}

export async function loadAssistantEvents(runId: string, after = 0) {
  return adminApi.assistant.listEvents(runId, after);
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
