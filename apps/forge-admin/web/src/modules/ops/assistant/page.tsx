import { ClearOutlined, RobotOutlined, SendOutlined } from "@ant-design/icons";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { App, Button, Card, Input, Modal, Space, Typography, type InputRef } from "antd";
import {
  memo,
  useCallback,
  useEffect,
  useRef,
  useState,
  type ReactNode,
  type RefObject,
} from "react";
import { useTranslation } from "react-i18next";
import { useLocation, useSearchParams } from "react-router";
import { adminQueryKeys } from "@/core/query/keys";
import { AdminPage } from "@/ui/AdminPage";
import {
  cancelAssistantRun,
  deleteAssistantConversation,
  listAssistantConversations,
  loadAssistantConversation,
  loadAssistantEvents,
  loadAssistantFeedback,
  openAssistantEventSse,
  regenerateAssistantConversation,
  renameAssistantConversation,
  startAssistantTurn,
  submitAssistantApproval,
  submitAssistantFeedback,
} from "./api";
import {
  ApprovalPanel,
  deriveApprovalUiState,
  type ApprovalDecidedInput,
  type ApprovalRequiredInput,
} from "./ApprovalPanel";
import {
  AssistantSurfaceState,
  composerDisabledForSurface,
  type AssistantSurfaceKind,
} from "./AssistantSurfaceState";
import { ConversationList } from "./ConversationList";
import { followAssistantEvents } from "./eventStream";
import {
  FeedbackButtons,
  type FeedbackRating,
} from "./FeedbackButtons";
import { MarkdownMessage } from "./MarkdownMessage";
import {
  AssistantRunMeta,
  shouldRefreshRunMeta,
} from "./RunMeta";
import {
  bannerKindFromTransport,
  StreamStatusBanner,
  type StreamBannerKind,
} from "./StreamStatusBanner";
import { buildToolTimeline, ToolTimeline } from "./ToolTimeline";

type ChatRole = "user" | "assistant" | "system";

export type ChatBubble = {
  id: string;
  role: ChatRole;
  text: string;
};

type ApprovalSession = {
  runId: string;
  required: ApprovalRequiredInput;
  decided: ApprovalDecidedInput | null;
};

function newId() {
  return `${Date.now()}-${Math.random().toString(36).slice(2, 8)}`;
}

function payloadText(payload: unknown): string {
  if (!payload || typeof payload !== "object") return "";
  const obj = payload as Record<string, unknown>;
  if (typeof obj.content === "string") return obj.content;
  if (typeof obj.text === "string") return obj.text;
  return "";
}

function toolKeyFromPayload(payload: unknown): string {
  if (!payload || typeof payload !== "object") return "";
  const obj = payload as Record<string, unknown>;
  if (typeof obj.tool_call_key === "string" && obj.tool_call_key.trim()) {
    return obj.tool_call_key;
  }
  return "";
}

function approvalRequiredFromPayload(payload: unknown): ApprovalRequiredInput {
  if (!payload || typeof payload !== "object") return {};
  const obj = payload as Record<string, unknown>;
  return {
    tool_call_key:
      typeof obj.tool_call_key === "string" ? obj.tool_call_key : null,
    summary: typeof obj.summary === "string" ? obj.summary : null,
    expires_at_unix:
      typeof obj.expires_at_unix === "number" ? obj.expires_at_unix : null,
  };
}

function approvalDecidedFromPayload(payload: unknown): ApprovalDecidedInput {
  if (!payload || typeof payload !== "object") return {};
  const obj = payload as Record<string, unknown>;
  return {
    tool_call_key:
      typeof obj.tool_call_key === "string" ? obj.tool_call_key : null,
    approved: typeof obj.approved === "boolean" ? obj.approved : null,
    reason: typeof obj.reason === "string" ? obj.reason : null,
  };
}

function streamBannerLabel(
  kind: StreamBannerKind,
  t: (key: string) => string,
): string {
  switch (kind) {
    case "reconnecting":
      return t("assistant.streamReconnecting");
    case "interrupted":
      return t("assistant.streamInterrupted");
    case "failed":
      return t("assistant.streamFailed");
    case "offline":
      return t("assistant.streamOffline");
    default:
      return "";
  }
}

export type AssistantTranscriptProps = {
  bubbles: ChatBubble[];
  draftReply: string;
  youLabel: string;
  systemLabel: string;
  botLabel: string;
  copyLabel: string;
  editLabel: string;
  regenerateLabel: string;
  actionsDisabled?: boolean;
  listRef?: RefObject<HTMLDivElement | null>;
  onCopy?: (text: string) => void;
  onEdit?: (userText: string) => void;
  onRegenerate?: () => void;
};

/** Memoized transcript so composer keystrokes do not reconcile the bubble list. */
export const AssistantTranscript = memo(function AssistantTranscript({
  bubbles,
  draftReply,
  youLabel,
  systemLabel,
  botLabel,
  copyLabel,
  editLabel,
  regenerateLabel,
  actionsDisabled,
  listRef,
  onCopy,
  onEdit,
  onRegenerate,
}: AssistantTranscriptProps) {
  const lastAssistantIdx = (() => {
    for (let i = bubbles.length - 1; i >= 0; i -= 1) {
      if (bubbles[i]?.role === "assistant") return i;
    }
    return -1;
  })();
  const lastUserBefore = (idx: number) => {
    for (let i = idx - 1; i >= 0; i -= 1) {
      if (bubbles[i]?.role === "user") return bubbles[i]!.text;
    }
    return "";
  };

  return (
    <div ref={listRef} style={{ flex: 1, overflow: "auto", maxHeight: 480 }}>
      {bubbles.map((b, idx) => (
        <div key={b.id} style={{ marginBottom: 8 }} data-testid={`assistant-bubble-${b.role}`}>
          <Typography.Text strong>
            {b.role === "user" ? youLabel : b.role === "system" ? systemLabel : botLabel}
          </Typography.Text>
          {b.role === "assistant" || b.role === "system" ? (
            <MarkdownMessage text={b.text} />
          ) : (
            <div style={{ whiteSpace: "pre-wrap" }}>{b.text}</div>
          )}
          {b.role === "assistant" && idx === lastAssistantIdx && !draftReply ? (
            <Space size="small" style={{ marginTop: 4 }}>
              <Button
                type="link"
                size="small"
                disabled={actionsDisabled}
                data-testid="assistant-action-copy"
                onClick={() => onCopy?.(b.text)}
              >
                {copyLabel}
              </Button>
              <Button
                type="link"
                size="small"
                disabled={actionsDisabled || !lastUserBefore(idx)}
                data-testid="assistant-action-edit"
                onClick={() => onEdit?.(lastUserBefore(idx))}
              >
                {editLabel}
              </Button>
              <Button
                type="link"
                size="small"
                disabled={actionsDisabled}
                data-testid="assistant-action-regenerate"
                onClick={() => onRegenerate?.()}
              >
                {regenerateLabel}
              </Button>
            </Space>
          ) : null}
        </div>
      ))}
      {draftReply ? (
        <div style={{ marginBottom: 8 }}>
          <Typography.Text strong>{botLabel}</Typography.Text>
          <MarkdownMessage text={draftReply} />
        </div>
      ) : null}
    </div>
  );
});

export type AssistantComposerProps = {
  disabled?: boolean;
  loading?: boolean;
  placeholder: string;
  sendLabel: string;
  seedValue?: string | null;
  seedKey?: number;
  inputRef?: RefObject<InputRef | null>;
  onSend: (text: string) => void | Promise<void>;
};

/** Owns the input state so typing does not re-render the parent transcript. */
export function AssistantComposer({
  disabled,
  loading,
  placeholder,
  sendLabel,
  seedValue,
  seedKey = 0,
  inputRef,
  onSend,
}: AssistantComposerProps) {
  const [input, setInput] = useState("");

  useEffect(() => {
    if (seedValue != null) {
      setInput(seedValue);
    }
  }, [seedKey, seedValue]);

  const submit = () => {
    const text = input.trim();
    if (!text || disabled) return;
    setInput("");
    void onSend(text);
  };

  return (
    <Space.Compact style={{ width: "100%" }}>
      <Input
        ref={inputRef}
        value={input}
        onChange={(e) => setInput(e.target.value)}
        onPressEnter={submit}
        placeholder={placeholder}
        disabled={disabled}
        prefix={<RobotOutlined />}
        data-testid="assistant-composer-input"
      />
      <Button
        type="primary"
        icon={<SendOutlined />}
        loading={loading}
        onClick={submit}
        data-testid="assistant-composer-send"
      >
        {sendLabel}
      </Button>
    </Space.Compact>
  );
}

export default function AssistantPage() {
  const { t } = useTranslation();
  const { message, modal } = App.useApp();
  const location = useLocation();
  const [searchParams, setSearchParams] = useSearchParams();
  const queryClient = useQueryClient();
  const conversationId = searchParams.get("c");
  const [busy, setBusy] = useState(false);
  const [activeRunId, setActiveRunId] = useState<string | null>(null);
  const [metaRunId, setMetaRunId] = useState<string | null>(null);
  const [approval, setApproval] = useState<ApprovalSession | null>(null);
  const [streamBanner, setStreamBanner] = useState<StreamBannerKind>(null);
  const [approvalBusy, setApprovalBusy] = useState(false);
  const [online, setOnline] = useState(
    typeof navigator === "undefined" ? true : navigator.onLine,
  );
  const [runFailed, setRunFailed] = useState(false);
  const [historyLoading, setHistoryLoading] = useState(false);
  const [feedbackRating, setFeedbackRating] = useState<FeedbackRating | null>(
    null,
  );
  const [feedbackBusy, setFeedbackBusy] = useState(false);
  const [draftReply, setDraftReply] = useState("");
  const [renameTarget, setRenameTarget] = useState<{
    id: string;
    summary: string;
  } | null>(null);
  const [renameValue, setRenameValue] = useState("");
  const [composerSeed, setComposerSeed] = useState<string | null>(null);
  const [composerSeedKey, setComposerSeedKey] = useState(0);
  const [toolEvents, setToolEvents] = useState<
    Array<{ kind: string; payload?: unknown }>
  >([]);
  const [bubbles, setBubbles] = useState<ChatBubble[]>([
    {
      id: "welcome",
      role: "system",
      text: t("assistant.welcome"),
    },
  ]);
  const listRef = useRef<HTMLDivElement | null>(null);
  const composerRef = useRef<InputRef | null>(null);
  const scrollRafRef = useRef<number | null>(null);
  const abortRef = useRef<AbortController | null>(null);
  const lastSeqRef = useRef(0);
  const resumeRunRef = useRef(false);
  const syncedListRef = useRef(false);

  const conversationsQuery = useQuery({
    queryKey: adminQueryKeys.assistant.conversations(),
    queryFn: () => listAssistantConversations({ pageSize: 50 }),
  });

  const selectConversation = useCallback(
    (id: string) => {
      setSearchParams(
        (prev) => {
          const next = new URLSearchParams(prev);
          next.set("c", id);
          return next;
        },
        { replace: true },
      );
    },
    [setSearchParams],
  );

  const createConversation = useCallback(() => {
    const id = `ui-${newId()}`;
    selectConversation(id);
    setApproval(null);
    setApprovalBusy(false);
    setStreamBanner(null);
    setActiveRunId(null);
    setMetaRunId(null);
    setDraftReply("");
    setToolEvents([]);
    setBubbles([
      {
        id: "welcome",
        role: "system",
        text: t("assistant.welcome"),
      },
    ]);
    queueMicrotask(() => composerRef.current?.focus?.());
  }, [selectConversation, t]);

  useEffect(() => {
    if (syncedListRef.current) return;
    if (conversationsQuery.isLoading) return;
    syncedListRef.current = true;
    if (conversationId) return;
    const first = conversationsQuery.data?.items[0]?.conversation_id;
    if (first) {
      selectConversation(first);
    } else {
      createConversation();
    }
  }, [
    conversationId,
    conversationsQuery.data?.items,
    conversationsQuery.isLoading,
    createConversation,
    selectConversation,
  ]);

  const scheduleScrollToBottom = useCallback(() => {
    if (scrollRafRef.current != null) return;
    scrollRafRef.current = window.requestAnimationFrame(() => {
      scrollRafRef.current = null;
      const el = listRef.current;
      if (el) el.scrollTop = el.scrollHeight;
    });
  }, []);

  useEffect(() => {
    scheduleScrollToBottom();
  }, [bubbles, busy, draftReply, scheduleScrollToBottom]);

  useEffect(
    () => () => {
      if (scrollRafRef.current != null) {
        window.cancelAnimationFrame(scrollRafRef.current);
      }
    },
    [],
  );

  const push = useCallback((role: ChatRole, text: string) => {
    setBubbles((prev) => [...prev, { id: newId(), role, text }]);
  }, []);

  useEffect(() => {
    const onOnline = () => setOnline(true);
    const onOffline = () => setOnline(false);
    window.addEventListener("online", onOnline);
    window.addEventListener("offline", onOffline);
    return () => {
      window.removeEventListener("online", onOnline);
      window.removeEventListener("offline", onOffline);
    };
  }, []);

  const refreshHistory = useCallback(async () => {
    if (!conversationId) return;
    // Draft ids are client-only until the first turn persists a conversation.
    if (conversationId.startsWith("ui-")) {
      setBubbles([
        {
          id: "welcome",
          role: "system",
          text: t("assistant.welcome"),
        },
      ]);
      setActiveRunId(null);
      setMetaRunId(null);
      setRunFailed(false);
      setHistoryLoading(false);
      return;
    }
    setHistoryLoading(true);
    try {
      const hist = await loadAssistantConversation(conversationId);
      const next: ChatBubble[] = [
        {
          id: "welcome",
          role: "system",
          text: t("assistant.welcome"),
        },
      ];
      for (const msg of hist.messages ?? []) {
        const role =
          msg.role === "user" || msg.role === "assistant" || msg.role === "system"
            ? msg.role
            : "assistant";
        const text = payloadText(msg.payload);
        if (text) next.push({ id: `m-${msg.message_seq}`, role, text });
      }
      setBubbles(next);
      resumeRunRef.current = Boolean(hist.active_run_id);
      setActiveRunId(hist.active_run_id);
      setRunFailed(String(hist.active_run_status ?? "") === "failed");
      if (hist.active_run_id) setMetaRunId(hist.active_run_id);
      else {
        const lastWithRun = [...(hist.messages ?? [])]
          .reverse()
          .find((m) => typeof m.run_id === "string" && m.run_id.trim());
        if (lastWithRun?.run_id) setMetaRunId(lastWithRun.run_id);
      }
    } catch {
      // Conversation may not exist yet (draft ui-* id).
      setBubbles([
        {
          id: "welcome",
          role: "system",
          text: t("assistant.welcome"),
        },
      ]);
      setActiveRunId(null);
      setMetaRunId(null);
      setRunFailed(false);
    } finally {
      setHistoryLoading(false);
    }
  }, [conversationId, t]);

  // query-boundary-exception: AI conversation history is a streaming/command surface.
  useEffect(() => {
    abortRef.current?.abort();
    setApproval(null);
    setApprovalBusy(false);
    setStreamBanner(null);
    setRunFailed(false);
    setFeedbackRating(null);
    setDraftReply("");
    setToolEvents([]);
    setMetaRunId(null);
    lastSeqRef.current = 0;
    void refreshHistory();
  }, [refreshHistory]);

  // query-boundary-exception: assistant feedback belongs to the AI conversation surface.
  useEffect(() => {
    if (!metaRunId) {
      setFeedbackRating(null);
      return;
    }
    let cancelled = false;
    void loadAssistantFeedback(metaRunId)
      .then((row) => {
        if (cancelled) return;
        setFeedbackRating(row.rating === 1 || row.rating === -1 ? row.rating : null);
      })
      .catch(() => {
        if (!cancelled) setFeedbackRating(null);
      });
    return () => {
      cancelled = true;
    };
  }, [metaRunId]);

  const followRun = useCallback(
    async (runId: string, after = 0) => {
      abortRef.current?.abort();
      const ac = new AbortController();
      abortRef.current = ac;
      setDraftReply("");
      setStreamBanner(null);
      if (after === 0) setToolEvents([]);
      let text = "";
      let sawApproval = false;
      const stream = await followAssistantEvents({
        runId,
        after,
        load: loadAssistantEvents,
        openSse: openAssistantEventSse,
        signal: ac.signal,
        intervalMs: 250,
        onTransport: (status) => {
          setStreamBanner(bannerKindFromTransport(status));
        },
        onEvent: (ev) => {
          lastSeqRef.current = Math.max(lastSeqRef.current, ev.seq);
          setStreamBanner(null);
          if (
            ev.kind === "tool_call_started" ||
            ev.kind === "tool_result" ||
            ev.kind === "approval_decided"
          ) {
            setToolEvents((prev) => [
              ...prev,
              { kind: ev.kind, payload: ev.payload },
            ]);
          }
          if (shouldRefreshRunMeta(ev.kind)) {
            void queryClient.invalidateQueries({
              queryKey: adminQueryKeys.assistant.run(runId),
            });
          }
          if (ev.kind === "text_delta") {
            const chunk =
              ev.payload && typeof ev.payload === "object"
                ? String((ev.payload as { text?: string }).text ?? "")
                : "";
            if (!chunk) return;
            text += chunk;
            setDraftReply(text);
          }
          if (ev.kind === "approval_required") {
            sawApproval = true;
            const required = approvalRequiredFromPayload(ev.payload);
            const key = toolKeyFromPayload(ev.payload);
            if (!key) {
              setApproval({
                runId,
                required,
                decided: null,
              });
              message.error(t("assistant.approvalMissingKey"));
              void refreshHistory();
              return;
            }
            setApproval({
              runId,
              required: {
                ...required,
                tool_call_key: key,
                summary:
                  required.summary ||
                  t("assistant.needsConfirm", { tool: key }),
              },
              decided: null,
            });
          }
          if (ev.kind === "approval_decided") {
            const decided = approvalDecidedFromPayload(ev.payload);
            setApprovalBusy(false);
            setApproval((prev) =>
              prev && prev.runId === runId
                ? { ...prev, decided }
                : {
                    runId,
                    required: {
                      tool_call_key: decided.tool_call_key,
                      summary: decided.tool_call_key,
                    },
                    decided,
                  },
            );
          }
          if (ev.kind === "run_failed") {
            setRunFailed(true);
            setStreamBanner("failed");
            setActiveRunId(null);
          }
          if (ev.kind === "run_finished" || ev.kind === "run_cancelled") {
            setRunFailed(false);
            setActiveRunId(null);
          }
          if (ev.kind === "message_interrupted") {
            setStreamBanner("interrupted");
          }
        },
      });
      lastSeqRef.current = Math.max(lastSeqRef.current, stream.lastSeq);
      if (text) {
        push("assistant", text);
        setDraftReply("");
      } else if (!sawApproval) {
        await refreshHistory();
      }
      if (stream.gap) {
        setStreamBanner("interrupted");
        await refreshHistory();
        // Honest resume: keep last contiguous seq; do not invent missing events.
        lastSeqRef.current = stream.lastSeq;
      }
      if (stream.error && stream.error !== "aborted") {
        setStreamBanner((prev) => prev ?? "failed");
      }
    },
    [message, push, queryClient, refreshHistory, t],
  );

  // query-boundary-exception: resuming a durable AI run is a command/tool-event surface.
  useEffect(() => {
    if (!resumeRunRef.current || !activeRunId) return;
    resumeRunRef.current = false;
    void followRun(activeRunId, 0);
  }, [activeRunId, followRun]);

  const send = useCallback(
    async (text: string) => {
      if (!conversationId) return;
      setBusy(true);
      try {
        const accept = await startAssistantTurn(conversationId, text, {
          route: location.pathname || "/admin",
          resource_id: null,
          record_id: null,
          filters: {},
          selection: null,
        });
        setActiveRunId(accept.run_id);
        setMetaRunId(accept.run_id);
        lastSeqRef.current = 0;
        void queryClient.invalidateQueries({
          queryKey: adminQueryKeys.assistant.conversations(),
        });
        void queryClient.invalidateQueries({
          queryKey: adminQueryKeys.assistant.run(accept.run_id),
        });
        const status = String(accept.status);
        if (status.includes("approval")) {
          await followRun(accept.run_id, 0);
        } else if (status === "done" || status === "failed" || status === "cancelled") {
          await refreshHistory();
        } else {
          await followRun(accept.run_id, 0);
        }
      } catch (error) {
        const err = error as Error & { body?: { code?: string } };
        const code = err.body?.code;
        if (code === "run_active" || code === "run_waiting_approval") {
          message.warning(t("assistant.conflictActive"));
        } else {
          message.error(err.message || t("assistant.sendFailed"));
        }
      } finally {
        setBusy(false);
      }
    },
    [
      conversationId,
      followRun,
      location.pathname,
      message,
      queryClient,
      refreshHistory,
      t,
    ],
  );

  const onSend = useCallback(
    async (text: string) => {
      push("user", text);
      await send(text);
    },
    [push, send],
  );

  const renameMutation = useMutation({
    mutationFn: ({ id, summary }: { id: string; summary: string }) =>
      renameAssistantConversation(id, summary),
    onSuccess: async (_data, vars) => {
      await queryClient.invalidateQueries({
        queryKey: adminQueryKeys.assistant.conversations(),
      });
      await queryClient.invalidateQueries({
        queryKey: adminQueryKeys.assistant.conversation(vars.id),
      });
    },
  });

  const deleteMutation = useMutation({
    mutationFn: (id: string) => deleteAssistantConversation(id),
    onSuccess: async (_data, id) => {
      await queryClient.invalidateQueries({
        queryKey: adminQueryKeys.assistant.conversations(),
      });
      await queryClient.invalidateQueries({
        queryKey: adminQueryKeys.assistant.conversation(id),
      });
      if (conversationId === id) {
        syncedListRef.current = false;
        createConversation();
      }
    },
  });

  const onRename = (id: string, currentSummary: string) => {
    setRenameTarget({ id, summary: currentSummary });
    setRenameValue(currentSummary);
  };

  const submitRename = async () => {
    if (!renameTarget) return;
    const summary = renameValue.trim();
    if (!summary) {
      message.error(t("assistant.renamePlaceholder"));
      return;
    }
    await renameMutation.mutateAsync({ id: renameTarget.id, summary });
    setRenameTarget(null);
  };

  const onDelete = (id: string) => {
    modal.confirm({
      title: t("assistant.deleteConfirm"),
      okText: t("assistant.delete"),
      okButtonProps: { danger: true },
      onOk: async () => {
        await deleteMutation.mutateAsync(id);
      },
    });
  };

  const approvalUi = approval
    ? deriveApprovalUiState({
        required: approval.required,
        decided: approval.decided,
        busy: approvalBusy,
      })
    : null;

  const decideApproval = async (decision: "approve" | "reject") => {
    if (!approval || !approvalUi?.canApprove || !approvalUi.toolCallKey) return;
    const current = approval;
    const key = approvalUi.toolCallKey;
    const runDecision = async () => {
      setApprovalBusy(true);
      setBusy(true);
      try {
        await submitAssistantApproval(current.runId, key, decision);
        setApproval((prev) =>
          prev
            ? {
                ...prev,
                decided: {
                  tool_call_key: key,
                  approved: decision === "approve",
                },
              }
            : prev,
        );
        if (decision === "approve") {
          await followRun(current.runId, lastSeqRef.current);
          await refreshHistory();
        }
      } catch (error) {
        message.error((error as Error).message || t("assistant.sendFailed"));
      } finally {
        setApprovalBusy(false);
        setBusy(false);
      }
    };
    if (decision === "approve") {
      modal.confirm({
        title: t("assistant.confirmTitle"),
        content: t("assistant.confirmBody", {
          tool: approvalUi.summary || key,
        }),
        okText: t("assistant.confirmOk"),
        cancelText: t("assistant.confirmCancel"),
        onOk: () => runDecision(),
      });
      return;
    }
    await runDecision();
  };

  const onCancelRun = async () => {
    if (!activeRunId) return;
    abortRef.current?.abort();
    try {
      await cancelAssistantRun(activeRunId);
      setApproval(null);
      setApprovalBusy(false);
      message.info(t("assistant.cancelled"));
      await followRun(activeRunId, lastSeqRef.current);
      await refreshHistory();
    } catch (error) {
      message.error((error as Error).message || t("assistant.sendFailed"));
    }
  };

  const onCopyAssistant = useCallback(
    async (text: string) => {
      try {
        await navigator.clipboard.writeText(text);
        message.success(t("assistant.copied"));
      } catch {
        message.error(t("assistant.sendFailed"));
      }
    },
    [message, t],
  );

  const onFeedback = useCallback(
    async (rating: FeedbackRating) => {
      if (!metaRunId || feedbackBusy) return;
      const previous = feedbackRating;
      setFeedbackRating(rating);
      setFeedbackBusy(true);
      try {
        await submitAssistantFeedback(metaRunId, rating);
        message.success(t("assistant.feedbackSaved"));
      } catch (error) {
        setFeedbackRating(previous);
        message.error((error as Error).message || t("assistant.sendFailed"));
      } finally {
        setFeedbackBusy(false);
      }
    },
    [feedbackBusy, feedbackRating, message, metaRunId, t],
  );

  const onEditUser = useCallback(
    (userText: string) => {
      setComposerSeed(userText);
      setComposerSeedKey((k) => k + 1);
      queueMicrotask(() => composerRef.current?.focus?.());
    },
    [],
  );

  const onRegenerate = useCallback(async () => {
    if (!conversationId || busy || activeRunId) return;
    setBusy(true);
    try {
      const accept = await regenerateAssistantConversation(conversationId);
      setActiveRunId(accept.run_id);
      setMetaRunId(accept.run_id);
      lastSeqRef.current = 0;
      void queryClient.invalidateQueries({
        queryKey: adminQueryKeys.assistant.conversations(),
      });
      void queryClient.invalidateQueries({
        queryKey: adminQueryKeys.assistant.conversation(conversationId),
      });
      void queryClient.invalidateQueries({
        queryKey: adminQueryKeys.assistant.run(accept.run_id),
      });
      const status = String(accept.status);
      if (status === "done" || status === "failed" || status === "cancelled") {
        await refreshHistory();
      } else {
        await followRun(accept.run_id, 0);
      }
    } catch (error) {
      const err = error as Error & { body?: { code?: string } };
      if (err.body?.code === "run_active" || err.body?.code === "run_waiting_approval") {
        message.warning(t("assistant.conflictActive"));
      } else {
        message.error(err.message || t("assistant.sendFailed"));
      }
    } finally {
      setBusy(false);
    }
  }, [
    activeRunId,
    busy,
    conversationId,
    followRun,
    message,
    queryClient,
    refreshHistory,
    t,
  ]);

  const clearChat = () => {
    abortRef.current?.abort();
    setApproval(null);
    setApprovalBusy(false);
    setStreamBanner(null);
    setActiveRunId(null);
    setMetaRunId(null);
    setDraftReply("");
    setBubbles([
      {
        id: newId(),
        role: "system",
        text: t("assistant.welcome"),
      },
    ]);
  };

  const extras: ReactNode = (
    <Space>
      {activeRunId ? (
        <Button data-testid="assistant-action-stop" onClick={() => void onCancelRun()}>
          {t("assistant.stop")}
        </Button>
      ) : null}
      <Button icon={<ClearOutlined />} onClick={clearChat}>
        {t("assistant.clear")}
      </Button>
    </Space>
  );

  const items = conversationsQuery.data?.items ?? [];
  const onlyWelcome =
    bubbles.length === 1 &&
    bubbles[0]?.role === "system" &&
    !draftReply &&
    !activeRunId;
  const surfaceKind: AssistantSurfaceKind = !online
    ? "offline"
    : historyLoading
      ? "loading"
      : runFailed
        ? "failed"
        : streamBanner === "reconnecting"
          ? "reconnecting"
          : streamBanner === "interrupted"
            ? "interrupted"
            : draftReply || busy
              ? "streaming"
              : onlyWelcome
                ? "empty"
                : null;

  return (
    <AdminPage title={t("assistant.title")} extra={extras}>
      <Typography.Paragraph type="secondary">
        {t("assistant.contextHint", { route: location.pathname || "/admin" })}
      </Typography.Paragraph>
      <div style={{ display: "flex", gap: 16, alignItems: "stretch" }}>
        <ConversationList
          items={items}
          selectedId={conversationId}
          titleLabel={t("assistant.conversations")}
          untitledLabel={t("assistant.untitled")}
          emptyLabel={t("assistant.emptyList")}
          newLabel={t("assistant.newConversation")}
          renameLabel={t("assistant.rename")}
          deleteLabel={t("assistant.delete")}
          onSelect={selectConversation}
          onCreate={createConversation}
          onRename={onRename}
          onDelete={onDelete}
        />
        <Card className="fa-card" style={{ flex: 1 }}>
          <div style={{ display: "flex", flexDirection: "column", gap: 12, minHeight: 360 }}>
            <AssistantSurfaceState
              kind={surfaceKind}
              welcomeLabel={t("assistant.welcome")}
              loadingLabel={t("assistant.surfaceLoading")}
              failedLabel={t("assistant.surfaceFailed")}
              retryLabel={t("assistant.surfaceRetry")}
              offlineLabel={t("assistant.surfaceOffline")}
              onRetry={() => {
                setRunFailed(false);
                void onRegenerate();
              }}
            />
            <AssistantTranscript
              bubbles={bubbles}
              draftReply={draftReply}
              youLabel={t("assistant.you")}
              systemLabel={t("assistant.system")}
              botLabel={t("assistant.bot")}
              copyLabel={t("assistant.copy")}
              editLabel={t("assistant.edit")}
              regenerateLabel={t("assistant.regenerate")}
              actionsDisabled={busy || !!activeRunId || !online}
              listRef={listRef}
              onCopy={(text) => void onCopyAssistant(text)}
              onEdit={onEditUser}
              onRegenerate={() => void onRegenerate()}
            />
            <StreamStatusBanner
              kind={streamBanner}
              label={streamBannerLabel(streamBanner, t)}
            />
            <AssistantRunMeta
              runId={metaRunId}
              statusLabel={t("assistant.runMetaStatus")}
              modelLabel={t("assistant.runMetaModel")}
              routeLabel={t("assistant.runMetaRoute")}
              promptLabel={t("assistant.runMetaPrompt")}
              tokensLabel={t("assistant.runMetaTokens")}
              latencyLabel={t("assistant.runMetaLatency")}
              costLabel={t("assistant.runMetaCost")}
              unknownLabel={t("assistant.runMetaUnknown")}
            />
            {metaRunId && !activeRunId ? (
              <FeedbackButtons
                rating={feedbackRating}
                disabled={feedbackBusy || busy}
                upLabel={t("assistant.feedbackUp")}
                downLabel={t("assistant.feedbackDown")}
                onRate={(rating) => void onFeedback(rating)}
              />
            ) : null}
            {buildToolTimeline(toolEvents).length > 0 ? (
              <ToolTimeline
                items={buildToolTimeline(toolEvents)}
                titleLabel={t("assistant.toolTimeline")}
                emptyLabel={t("assistant.toolTimelineEmpty")}
                failedLabel={t("assistant.toolFailed")}
                headingFallback={t("assistant.citationHeading")}
                decisionApprovedLabel={t("assistant.decisionApproved")}
                decisionRejectedLabel={t("assistant.decisionRejected")}
              />
            ) : null}
            {approvalUi ? (
              <ApprovalPanel
                state={approvalUi}
                approveLabel={t("assistant.confirmOk")}
                denyLabel={t("assistant.approvalDeny")}
                errorLabel={t("assistant.approvalMissingKey")}
                pendingLabel={t("assistant.approvalPending")}
                approvedLabel={t("assistant.approvalApproved")}
                deniedLabel={t("assistant.approvalDenied")}
                expiredLabel={t("assistant.approvalExpired")}
                staleLabel={t("assistant.approvalStale")}
                onApprove={() => void decideApproval("approve")}
                onDeny={() => void decideApproval("reject")}
              />
            ) : null}
            <AssistantComposer
              disabled={
                busy ||
                !conversationId ||
                composerDisabledForSurface(surfaceKind)
              }
              loading={busy}
              placeholder={t("assistant.placeholder")}
              sendLabel={t("assistant.send")}
              seedValue={composerSeed}
              seedKey={composerSeedKey}
              inputRef={composerRef}
              onSend={onSend}
            />
          </div>
        </Card>
      </div>
      <Modal
        open={renameTarget != null}
        title={t("assistant.renameTitle")}
        okText={t("assistant.rename")}
        onOk={() => void submitRename()}
        onCancel={() => setRenameTarget(null)}
        destroyOnHidden
      >
        <Input
          value={renameValue}
          onChange={(e) => setRenameValue(e.target.value)}
          placeholder={t("assistant.renamePlaceholder")}
          data-testid="assistant-rename-input"
        />
      </Modal>
    </AdminPage>
  );
}
