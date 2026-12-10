import { ClearOutlined, RobotOutlined, SendOutlined } from "@ant-design/icons";
import { App, Button, Card, Input, Space, Typography } from "antd";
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
import { useLocation } from "react-router";
import { AdminPage } from "@/ui/AdminPage";
import {
  cancelAssistantRun,
  loadAssistantConversation,
  loadAssistantEvents,
  openAssistantEventSse,
  startAssistantTurn,
  submitAssistantApproval,
} from "./api";
import { followAssistantEvents } from "./eventStream";

type ChatRole = "user" | "assistant" | "system";

export type ChatBubble = {
  id: string;
  role: ChatRole;
  text: string;
};

type PendingApproval = {
  runId: string;
  toolCallKey: string;
  summary: string;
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
  if (typeof obj.tool_call_key === "string") return obj.tool_call_key;
  if (typeof obj.summary === "string") return obj.summary;
  return "";
}

export type AssistantTranscriptProps = {
  bubbles: ChatBubble[];
  draftReply: string;
  youLabel: string;
  systemLabel: string;
  botLabel: string;
  listRef?: RefObject<HTMLDivElement | null>;
};

/** Memoized transcript so composer keystrokes do not reconcile the bubble list. */
export const AssistantTranscript = memo(function AssistantTranscript({
  bubbles,
  draftReply,
  youLabel,
  systemLabel,
  botLabel,
  listRef,
}: AssistantTranscriptProps) {
  return (
    <div ref={listRef} style={{ flex: 1, overflow: "auto", maxHeight: 480 }}>
      {bubbles.map((b) => (
        <div key={b.id} style={{ marginBottom: 8 }}>
          <Typography.Text strong>
            {b.role === "user" ? youLabel : b.role === "system" ? systemLabel : botLabel}
          </Typography.Text>
          <div>{b.text}</div>
        </div>
      ))}
      {draftReply ? (
        <div style={{ marginBottom: 8 }}>
          <Typography.Text strong>{botLabel}</Typography.Text>
          <div>{draftReply}</div>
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
  onSend: (text: string) => void | Promise<void>;
};

/** Owns the input state so typing does not re-render the parent transcript. */
export function AssistantComposer({
  disabled,
  loading,
  placeholder,
  sendLabel,
  onSend,
}: AssistantComposerProps) {
  const [input, setInput] = useState("");

  const submit = () => {
    const text = input.trim();
    if (!text || disabled) return;
    setInput("");
    void onSend(text);
  };

  return (
    <Space.Compact style={{ width: "100%" }}>
      <Input
        value={input}
        onChange={(e) => setInput(e.target.value)}
        onPressEnter={submit}
        placeholder={placeholder}
        disabled={disabled}
        prefix={<RobotOutlined />}
      />
      <Button
        type="primary"
        icon={<SendOutlined />}
        loading={loading}
        onClick={submit}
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
  const [conversationId] = useState(() => `ui-${newId()}`);
  const [busy, setBusy] = useState(false);
  const [activeRunId, setActiveRunId] = useState<string | null>(null);
  const [pending, setPending] = useState<PendingApproval | null>(null);
  const [draftReply, setDraftReply] = useState("");
  const [bubbles, setBubbles] = useState<ChatBubble[]>([
    {
      id: "welcome",
      role: "system",
      text: t("assistant.welcome"),
    },
  ]);
  const listRef = useRef<HTMLDivElement | null>(null);
  const scrollRafRef = useRef<number | null>(null);
  const abortRef = useRef<AbortController | null>(null);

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

  const refreshHistory = useCallback(async () => {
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
      setActiveRunId(hist.active_run_id);
    } catch {
      // Conversation may not exist yet.
    }
  }, [conversationId, t]);

  useEffect(() => {
    void refreshHistory();
  }, [refreshHistory]);

  const followRun = useCallback(
    async (runId: string) => {
      abortRef.current?.abort();
      const ac = new AbortController();
      abortRef.current = ac;
      setDraftReply("");
      let text = "";
      let sawApproval = false;
      const stream = await followAssistantEvents({
        runId,
        load: loadAssistantEvents,
        openSse: openAssistantEventSse,
        signal: ac.signal,
        intervalMs: 250,
        // Render each delta as it arrives instead of replaying the finished
        // stream in one synchronous loop (React would batch that into a
        // single paint and the answer would pop in all at once).
        onEvent: (ev) => {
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
            const key = toolKeyFromPayload(ev.payload);
            setPending({
              runId,
              toolCallKey: key || "tool",
              summary: t("assistant.needsConfirm", { tool: key || "tool" }),
            });
          }
        },
      });
      if (text) {
        push("assistant", text);
        setDraftReply("");
      } else if (!sawApproval) {
        await refreshHistory();
      }
      if (stream.gap) {
        await refreshHistory();
      }
    },
    [push, refreshHistory, t],
  );

  const send = useCallback(
    async (text: string) => {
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
        const status = String(accept.status);
        if (status.includes("approval")) {
          await followRun(accept.run_id);
        } else if (status === "done" || status === "failed" || status === "cancelled") {
          await refreshHistory();
        } else {
          await followRun(accept.run_id);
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
    [conversationId, followRun, location.pathname, message, refreshHistory, t],
  );

  const onSend = useCallback(
    async (text: string) => {
      push("user", text);
      await send(text);
    },
    [push, send],
  );

  const confirmPending = () => {
    if (!pending) return;
    const current = pending;
    modal.confirm({
      title: t("assistant.confirmTitle"),
      content: t("assistant.confirmBody", { tool: current.summary }),
      okText: t("assistant.confirmOk"),
      cancelText: t("assistant.confirmCancel"),
      onOk: async () => {
        setBusy(true);
        try {
          await submitAssistantApproval(
            current.runId,
            current.toolCallKey,
            "approve",
          );
          setPending(null);
          await followRun(current.runId);
          await refreshHistory();
        } catch (error) {
          message.error((error as Error).message || t("assistant.sendFailed"));
        } finally {
          setBusy(false);
        }
      },
      onCancel: async () => {
        try {
          await submitAssistantApproval(
            current.runId,
            current.toolCallKey,
            "reject",
          );
        } catch {
          // ignore
        }
        setPending(null);
      },
    });
  };

  const onCancelRun = async () => {
    if (!activeRunId) return;
    abortRef.current?.abort();
    try {
      await cancelAssistantRun(activeRunId);
      setPending(null);
      message.info(t("assistant.cancelled"));
      await refreshHistory();
    } catch (error) {
      message.error((error as Error).message || t("assistant.sendFailed"));
    }
  };

  const clearChat = () => {
    abortRef.current?.abort();
    setPending(null);
    setActiveRunId(null);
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
        <Button onClick={() => void onCancelRun()}>{t("assistant.cancelRun")}</Button>
      ) : null}
      <Button icon={<ClearOutlined />} onClick={clearChat}>
        {t("assistant.clear")}
      </Button>
    </Space>
  );

  return (
    <AdminPage title={t("assistant.title")} extra={extras}>
      <Typography.Paragraph type="secondary">
        {t("assistant.contextHint", { route: location.pathname || "/admin" })}
      </Typography.Paragraph>
      <Card>
        <div style={{ display: "flex", flexDirection: "column", gap: 12, minHeight: 360 }}>
          <AssistantTranscript
            bubbles={bubbles}
            draftReply={draftReply}
            youLabel={t("assistant.you")}
            systemLabel={t("assistant.system")}
            botLabel={t("assistant.bot")}
            listRef={listRef}
          />
          {pending ? (
            <Button type="primary" onClick={confirmPending} disabled={busy}>
              {t("assistant.confirmOk")}
            </Button>
          ) : null}
          <AssistantComposer
            disabled={busy}
            loading={busy}
            placeholder={t("assistant.placeholder")}
            sendLabel={t("assistant.send")}
            onSend={onSend}
          />
        </div>
      </Card>
    </AdminPage>
  );
}
