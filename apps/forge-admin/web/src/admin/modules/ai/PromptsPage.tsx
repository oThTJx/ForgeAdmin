import { PlusOutlined, ReloadOutlined } from "@ant-design/icons";
import { DIALOG_WIDTHS } from "@/admin";
import { adminQueryKeys } from "@/admin/query/keys";
import { queryPolicy } from "@/admin/query/policies";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  App,
  Button,
  Drawer,
  Form,
  Input,
  Space,
  Table,
  Tag,
  Typography,
} from "antd";
import { useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { AdminPage } from "@/components/AdminPage";
import { aiAdminApi } from "./api";
import { PromptVersionEditor } from "./PromptVersionEditor";
import { invalidateAiOverview, invalidateAiPrompts } from "./query";
import type { AiPromptRecord, AiPromptVersion, AiRouteDefinition } from "./types";

type PromptForm = {
  key: string;
  owner: string;
};

function asMessages(raw: unknown): Array<{ role: string; content: string }> {
  if (!Array.isArray(raw)) return [{ role: "system", content: "" }];
  return raw.map((item) => {
    const row = (item ?? {}) as Record<string, unknown>;
    return {
      role: String(row.role ?? "system"),
      content: String(row.content ?? ""),
    };
  });
}

export function PromptsPage() {
  const { t } = useTranslation();
  const { message } = App.useApp();
  const queryClient = useQueryClient();
  const [form] = Form.useForm<PromptForm>();
  const [open, setOpen] = useState(false);
  const [detail, setDetail] = useState<AiPromptRecord | null>(null);
  const [activeVersionId, setActiveVersionId] = useState<string | null>(null);
  const [draftMessages, setDraftMessages] = useState<
    Array<{ role: string; content: string }>
  >([]);
  /** UI gate: publish requires explicit permission flag (mirrored from session in product). */
  const [canPublish] = useState(true);

  const promptsQuery = useQuery({
    queryKey: adminQueryKeys.ai.prompts(),
    queryFn: async () => {
      const res = await aiAdminApi.listPrompts();
      return (res.items ?? []) as AiPromptRecord[];
    },
    ...queryPolicy.page,
  });

  const routesQuery = useQuery({
    queryKey: adminQueryKeys.ai.routes(),
    queryFn: async () => {
      const res = await aiAdminApi.listRoutes();
      return (res.items ?? []) as AiRouteDefinition[];
    },
    ...queryPolicy.reference,
  });

  const saveMutation = useMutation({
    mutationFn: async (values: PromptForm) => {
      const existing = promptsQuery.data?.find((p) => p.key === values.key);
      const versions =
        existing?.versions ??
        ([
          {
            version_id: "v1",
            status: "draft",
            content_hash: "",
            messages: [{ role: "system", content: "Hello {{name}}" }],
          },
        ] as AiPromptVersion[]);
      const body: AiPromptRecord = {
        key: values.key,
        owner: values.owner,
        active_version: existing?.active_version ?? null,
        versions,
      };
      await aiAdminApi.upsertPrompt(body);
      return body;
    },
    onSuccess: async () => {
      message.success(t("ai.saved"));
      setOpen(false);
      form.resetFields();
      await Promise.all([
        invalidateAiPrompts(queryClient),
        invalidateAiOverview(queryClient),
      ]);
    },
    onError: (err: Error) => message.error(err.message),
  });

  const persistVersionMutation = useMutation({
    mutationFn: async () => {
      if (!detail || !activeVersionId) return;
      const versions = (detail.versions ?? []).map((v) =>
        v.version_id === activeVersionId
          ? { ...v, messages: draftMessages }
          : v,
      );
      const body: AiPromptRecord = {
        ...detail,
        versions,
      };
      await aiAdminApi.upsertPrompt(body);
      return body;
    },
    onSuccess: async (body) => {
      if (!body) return;
      message.success(t("ai.saved"));
      setDetail(body);
      await invalidateAiPrompts(queryClient, body.key);
    },
    onError: (err: Error) => message.error(err.message),
  });

  const publishMutation = useMutation({
    mutationFn: async () => {
      if (!detail || !activeVersionId) throw new Error("missing version");
      if (!canPublish) throw new Error(t("ai.publishDenied"));
      await aiAdminApi.publishPrompt(detail.key, activeVersionId);
    },
    onSuccess: async () => {
      message.success(t("ai.published"));
      if (detail) await invalidateAiPrompts(queryClient, detail.key);
      const refreshed = await aiAdminApi.listPrompts();
      const next = (refreshed.items as AiPromptRecord[]).find((p) => p.key === detail?.key);
      if (next) {
        setDetail(next);
        const ver = next.versions?.find((v) => v.version_id === activeVersionId);
        if (ver) setDraftMessages(asMessages(ver.messages));
      }
    },
    onError: (err: Error) => message.error(err.message),
  });

  const bindings = useMemo(() => {
    if (!detail) return [];
    return (routesQuery.data ?? []).filter(
      (r) => r.prompt_binding?.prompt_key === detail.key,
    );
  }, [detail, routesQuery.data]);

  const activeVersion =
    detail?.versions?.find((v) => v.version_id === activeVersionId) ?? null;

  const rows = promptsQuery.data ?? [];

  return (
    <AdminPage
      title={t("ai.promptsTitle")}
      subtitle={t("ai.promptsHint")}
      extra={
        <Space>
          <Button
            icon={<ReloadOutlined />}
            onClick={() => void promptsQuery.refetch()}
            loading={promptsQuery.isFetching}
          >
            {t("ai.refresh")}
          </Button>
          <Button
            type="primary"
            icon={<PlusOutlined />}
            onClick={() => {
              form.setFieldsValue({ key: "", owner: "platform" });
              setOpen(true);
            }}
          >
            {t("ai.addPrompt")}
          </Button>
        </Space>
      }
    >
      <Table
        rowKey="key"
        loading={promptsQuery.isFetching}
        dataSource={rows}
        columns={[
          {
            title: "Key",
            dataIndex: "key",
            render: (v: string) => <Typography.Text code>{v}</Typography.Text>,
          },
          { title: t("ai.owner"), dataIndex: "owner" },
          {
            title: t("ai.activeVersion"),
            dataIndex: "active_version",
            render: (v?: string | null) => v ?? "—",
          },
          {
            title: t("ai.actions"),
            key: "actions",
            render: (_: unknown, row: AiPromptRecord) => (
              <Button
                size="small"
                onClick={() => {
                  setDetail(row);
                  const first = row.versions?.[0];
                  setActiveVersionId(first?.version_id ?? null);
                  setDraftMessages(asMessages(first?.messages));
                }}
              >
                {t("ai.open")}
              </Button>
            ),
          },
        ]}
      />

      <Drawer
        title={t("ai.addPrompt")}
        open={open}
        onClose={() => setOpen(false)}
        width={DIALOG_WIDTHS.formModal}
        destroyOnHidden
        extra={
          <Button type="primary" loading={saveMutation.isPending} onClick={() => form.submit()}>
            {t("ai.save")}
          </Button>
        }
      >
        <Form form={form} layout="vertical" onFinish={(v) => saveMutation.mutate(v)}>
          <Form.Item name="key" label="Key" rules={[{ required: true }]}>
            <Input />
          </Form.Item>
          <Form.Item name="owner" label={t("ai.owner")} rules={[{ required: true }]}>
            <Input />
          </Form.Item>
        </Form>
      </Drawer>

      <Drawer
        title={detail ? `${t("ai.promptsTitle")}: ${detail.key}` : ""}
        open={Boolean(detail)}
        onClose={() => {
          setDetail(null);
          setActiveVersionId(null);
        }}
        width={DIALOG_WIDTHS.detailDrawer}
        destroyOnHidden
      >
        {detail ? (
          <Space direction="vertical" style={{ width: "100%" }} size="large">
            <div>
              <Typography.Text type="secondary">{t("ai.routeBindings")}</Typography.Text>
              <div data-testid="prompt-route-bindings">
                {bindings.length === 0
                  ? "—"
                  : bindings.map((r) => (
                      <Tag key={r.key}>{r.key}</Tag>
                    ))}
              </div>
            </div>
            <Space wrap>
              {(detail.versions ?? []).map((v) => (
                <Button
                  key={v.version_id}
                  type={v.version_id === activeVersionId ? "primary" : "default"}
                  onClick={() => {
                    setActiveVersionId(v.version_id);
                    setDraftMessages(asMessages(v.messages));
                  }}
                >
                  {v.version_id} ({v.status})
                </Button>
              ))}
            </Space>
            {activeVersion ? (
              <>
                <PromptVersionEditor
                  versionId={activeVersion.version_id}
                  status={activeVersion.status}
                  messages={draftMessages}
                  variables={[{ name: "name", required: true }]}
                  canPublish={canPublish}
                  onChangeMessages={setDraftMessages}
                  onPublish={() => publishMutation.mutateAsync()}
                />
                {activeVersion.status === "draft" ? (
                  <Button
                    loading={persistVersionMutation.isPending}
                    onClick={() => persistVersionMutation.mutate()}
                  >
                    {t("ai.saveDraft")}
                  </Button>
                ) : null}
              </>
            ) : null}
          </Space>
        ) : null}
      </Drawer>
    </AdminPage>
  );
}
