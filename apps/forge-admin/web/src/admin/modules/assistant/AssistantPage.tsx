import { ClearOutlined, RobotOutlined, SendOutlined } from "@ant-design/icons";
import { App, Button, Card, Input, Space, Typography } from "antd";
import { useCallback, useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { AdminPage } from "../../../components/AdminPage";
import { adminApi } from "../../../forge-client";

type ChatRole = "user" | "assistant" | "system";

type ChatBubble = {
  id: string;
  role: ChatRole;
  text: string;
};

type PendingConfirm = {
  token: string;
  pending_tool: { name: string; arguments?: unknown };
};

function newId() {
  return `${Date.now()}-${Math.random().toString(36).slice(2, 8)}`;
}

export function AssistantPage() {
  const { t } = useTranslation();
  const { message, modal } = App.useApp();
  const [sessionId] = useState(() => `ui-${newId()}`);
  const [input, setInput] = useState("");
  const [busy, setBusy] = useState(false);
  const [pending, setPending] = useState<PendingConfirm | null>(null);
  const [bubbles, setBubbles] = useState<ChatBubble[]>([
    {
      id: "welcome",
      role: "system",
      text: t("assistant.welcome"),
    },
  ]);
  const bottomRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    bottomRef.current?.scrollIntoView({ behavior: "smooth", block: "end" });
  }, [bubbles, busy]);

  const push = useCallback((role: ChatRole, text: string) => {
    setBubbles((prev) => [...prev, { id: newId(), role, text }]);
  }, []);

  const send = useCallback(
    async (body: {
      message: string;
      confirmation_token?: string;
      pending_tool?: { name: string; arguments?: unknown };
      session_id: string;
    }) => {
      setBusy(true);
      try {
        const res = await adminApi.assistantChat(body);
        if (res.kind === "pending_confirmation") {
          setPending({ token: res.token, pending_tool: res.pending_tool });
          push(
            "assistant",
            t("assistant.needsConfirm", { tool: res.pending_tool.name }),
          );
          return;
        }
        setPending(null);
        push("assistant", res.text || t("assistant.emptyReply"));
      } catch (error) {
        message.error((error as Error).message || t("assistant.sendFailed"));
      } finally {
        setBusy(false);
      }
    },
    [message, push, t],
  );

  const onSubmit = async () => {
    const text = input.trim();
    if (!text || busy) return;
    setInput("");
    push("user", text);
    await send({ message: text, session_id: sessionId });
  };

  const confirmPending = () => {
    if (!pending) return;
    const token = pending.token;
    const pendingTool = pending.pending_tool;
    modal.confirm({
      title: t("assistant.confirmTitle"),
      content: t("assistant.confirmBody", { tool: pendingTool.name }),
      okText: t("assistant.confirmOk"),
      cancelText: t("assistant.confirmCancel"),
      onOk: async () => {
        await send({
          message: "",
          confirmation_token: token,
          pending_tool: pendingTool,
          session_id: sessionId,
        });
      },
      onCancel: () => setPending(null),
    });
  };

  const clearChat = () => {
    setPending(null);
    setBubbles([
      {
        id: newId(),
        role: "system",
        text: t("assistant.welcome"),
      },
    ]);
  };

  return (
    <AdminPage
      title={t("assistant.title")}
      subtitle={t("assistant.subtitle")}
      extra={
        <Button icon={<ClearOutlined />} onClick={clearChat} disabled={busy}>
          {t("assistant.clear")}
        </Button>
      }
    >
      <Card className="fa-assistant-card">
        <div className="fa-assistant-thread" role="log" aria-live="polite">
          {bubbles.map((b) => (
            <div
              key={b.id}
              className={`fa-assistant-bubble fa-assistant-bubble--${b.role}`}
            >
              {b.role === "assistant" ? (
                <RobotOutlined className="fa-assistant-icon" />
              ) : null}
              <Typography.Paragraph style={{ marginBottom: 0, whiteSpace: "pre-wrap" }}>
                {b.text}
              </Typography.Paragraph>
            </div>
          ))}
          {busy ? (
            <Typography.Text type="secondary">{t("assistant.thinking")}</Typography.Text>
          ) : null}
          <div ref={bottomRef} />
        </div>

        {pending ? (
          <Space style={{ marginBottom: 12 }}>
            <Typography.Text type="warning">
              {t("assistant.pendingHint", { tool: pending.pending_tool.name })}
            </Typography.Text>
            <Button type="primary" onClick={confirmPending} disabled={busy}>
              {t("assistant.confirmOk")}
            </Button>
            <Button
              onClick={() => setPending(null)}
              disabled={busy}
            >
              {t("assistant.confirmCancel")}
            </Button>
          </Space>
        ) : null}

        <Space.Compact style={{ width: "100%" }}>
          <Input.TextArea
            value={input}
            onChange={(e) => setInput(e.target.value)}
            placeholder={t("assistant.placeholder")}
            autoSize={{ minRows: 2, maxRows: 6 }}
            disabled={busy}
            onPressEnter={(e) => {
              if (!e.shiftKey) {
                e.preventDefault();
                void onSubmit();
              }
            }}
          />
          <Button
            type="primary"
            icon={<SendOutlined />}
            loading={busy}
            onClick={() => void onSubmit()}
            style={{ height: "auto" }}
          >
            {t("assistant.send")}
          </Button>
        </Space.Compact>
      </Card>
    </AdminPage>
  );
}
