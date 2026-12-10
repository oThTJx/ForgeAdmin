import { FileTextOutlined, PlusOutlined, ReloadOutlined } from "@ant-design/icons";
import { DIALOG_WIDTHS } from "@/core/platform/dialogs";
import { adminQueryKeys } from "@/core/query/keys";
import { queryPolicy } from "@/core/query/policies";
import { AdminPage } from "@/ui/AdminPage";
import { responsiveTableCell } from "@/ui/responsiveTableCell";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { App, Button, Drawer, Form, Input, Space, Table, Tag } from "antd";
import { useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import {
  AiCodeValue,
  AiDataSurface,
  AiEmptyState,
  AiEntityIdentity,
  AiPageToolbar,
  AiSection,
  AiStatusTag,
  AiWorkspaceSummary,
} from "../AiUi";
import { aiAdminApi } from "../api";
import { PromptVersionEditor } from "../PromptVersionEditor";
import { invalidateAiOverview, invalidateAiPrompts } from "../query";
import type { AiPromptRecord, AiPromptVersion, AiRouteDefinition } from "../types";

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

export default function PromptsPage() {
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
      const existing = promptsQuery.data?.find((prompt) => prompt.key === values.key);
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
      const versions = (detail.versions ?? []).map((version) =>
        version.version_id === activeVersionId
          ? { ...version, messages: draftMessages }
          : version,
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
      const next = (refreshed.items as AiPromptRecord[]).find(
        (prompt) => prompt.key === detail?.key,
      );
      if (next) {
        setDetail(next);
        const version = next.versions?.find(
          (candidate) => candidate.version_id === activeVersionId,
        );
        if (version) setDraftMessages(asMessages(version.messages));
      }
    },
    onError: (err: Error) => message.error(err.message),
  });

  const bindings = useMemo(() => {
    if (!detail) return [];
    return (routesQuery.data ?? []).filter(
      (route) => route.prompt_binding?.prompt_key === detail.key,
    );
  }, [detail, routesQuery.data]);

  const activeVersion =
    detail?.versions?.find((version) => version.version_id === activeVersionId) ?? null;
  const rows = promptsQuery.data ?? [];
  const publishedCount = rows.filter((row) => Boolean(row.active_version)).length;
  const promptBindingCount = (routesQuery.data ?? []).filter(
    (route) => Boolean(route.prompt_binding?.prompt_key),
  ).length;

  return (
    <AdminPage
      className="fa-ai-page"
      title={t("ai.promptsTitle")}
      extra={
        <AiPageToolbar>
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
        </AiPageToolbar>
      }
    >
      <div className="fa-ai-workspace">
        <AiWorkspaceSummary
          icon={<FileTextOutlined />}
          title={t("ai.promptsTitle")}
          description={t("ai.promptsHint")}
          metrics={[
            { label: t("ai.metric.promptKeys"), value: rows.length },
            { label: t("ai.metric.published"), value: publishedCount },
            { label: t("ai.metric.promptBindings"), value: promptBindingCount },
          ]}
        />
        <AiDataSurface>
          <Table
            className="fa-responsive-table"
            rowKey="key"
            loading={promptsQuery.isFetching}
            dataSource={rows}
            locale={{
              emptyText: (
                <AiEmptyState
                  title={t("ai.emptyPromptsTitle")}
                  description={t("ai.emptyPromptsBody")}
                  action={
                    <Button type="primary" onClick={() => setOpen(true)}>
                      {t("ai.addPrompt")}
                    </Button>
                  }
                />
              ),
            }}
            columns={[
          {
            title: "Key",
            dataIndex: "key",
            onCell: responsiveTableCell("Key"),
            render: (value: string, row: AiPromptRecord) => {
              const active = row.versions?.find(
                (version) => version.version_id === row.active_version,
              );
              return (
                <AiEntityIdentity
                  title={<AiCodeValue>{value}</AiCodeValue>}
                  subtitle={`${t("ai.owner")}: ${row.owner}`}
                  meta={
                    <AiStatusTag
                      status={
                        active?.status ?? (row.active_version ? "published" : "draft")
                      }
                    />
                  }
                />
              );
            },
          },
          {
            title: t("ai.activeVersion"),
            dataIndex: "active_version",
            onCell: responsiveTableCell(t("ai.activeVersion")),
            render: (value?: string | null) =>
              value ? <AiCodeValue>{value}</AiCodeValue> : "—",
          },
          {
            title: t("ai.version"),
            key: "versions",
            onCell: responsiveTableCell(t("ai.version")),
            render: (_: unknown, row: AiPromptRecord) => (
              <Tag>{row.versions?.length ?? 0}</Tag>
            ),
          },
          {
            title: t("ai.actions"),
            key: "actions",
            onCell: responsiveTableCell(t("ai.actions")),
            render: (_: unknown, row: AiPromptRecord) => (
              <Button
                size="small"
                onClick={() => {
                  setDetail(row);
                  const first =
                    row.versions?.find((version) => version.version_id === row.active_version) ??
                    row.versions?.[0];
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
        </AiDataSurface>
      </div>

      <Drawer
        title={t("ai.addPrompt")}
        open={open}
        onClose={() => setOpen(false)}
        width={DIALOG_WIDTHS.formDrawer}
        destroyOnHidden
        extra={
          <Button type="primary" loading={saveMutation.isPending} onClick={() => form.submit()}>
            {t("ai.save")}
          </Button>
        }
      >
        <Form form={form} layout="vertical" onFinish={(values) => saveMutation.mutate(values)} requiredMark="optional">
          <AiSection title={t("ai.sectionIdentity")} description={t("ai.promptsHint")}>
            <Form.Item name="key" label="Key" rules={[{ required: true }]}>
              <Input />
            </Form.Item>
            <Form.Item name="owner" label={t("ai.owner")} rules={[{ required: true }]}>
              <Input />
            </Form.Item>
          </AiSection>
        </Form>
      </Drawer>

      <Drawer
        title={detail ? detail.key : ""}
        open={Boolean(detail)}
        onClose={() => {
          setDetail(null);
          setActiveVersionId(null);
        }}
        width={DIALOG_WIDTHS.formDrawerWide}
        destroyOnHidden
      >
        {detail ? (
          <Space direction="vertical" style={{ width: "100%" }} size="large">
            <div className="fa-ai-detail-summary">
              <div className="fa-ai-detail-stat">
                <span>{t("ai.owner")}</span>
                <strong>{detail.owner}</strong>
              </div>
              <div className="fa-ai-detail-stat">
                <span>{t("ai.activeVersion")}</span>
                <strong>{detail.active_version ?? "—"}</strong>
              </div>
              <div className="fa-ai-detail-stat">
                <span>{t("ai.routeBindings")}</span>
                <strong>{bindings.length}</strong>
              </div>
            </div>
            <AiSection title={t("ai.sectionBindings")} description={t("ai.sectionBindingsHint")}>
              <div className="fa-ai-tabs" data-testid="prompt-route-bindings">
                {bindings.length === 0 ? (
                  <span>—</span>
                ) : (
                  bindings.map((route) => <Tag key={route.key}>{route.key}</Tag>)
                )}
              </div>
            </AiSection>
            <AiSection title={t("ai.promptVersion")} description={t("ai.promptsHint")}>
              <div className="fa-ai-tabs">
                {(detail.versions ?? []).map((version) => (
                  <Button
                    key={version.version_id}
                    type={version.version_id === activeVersionId ? "primary" : "default"}
                    onClick={() => {
                      setActiveVersionId(version.version_id);
                      setDraftMessages(asMessages(version.messages));
                    }}
                  >
                    {version.version_id}
                  </Button>
                ))}
              </div>
            </AiSection>
            {activeVersion ? (
              <PromptVersionEditor
                versionId={activeVersion.version_id}
                status={activeVersion.status}
                messages={draftMessages}
                variables={[{ name: "name", required: true }]}
                canPublish={canPublish}
                onChangeMessages={setDraftMessages}
                onPublish={() => publishMutation.mutateAsync()}
                onSaveDraft={
                  activeVersion.status === "draft"
                    ? async () => {
                        await persistVersionMutation.mutateAsync();
                      }
                    : undefined
                }
                savePending={persistVersionMutation.isPending}
              />
            ) : null}
          </Space>
        ) : null}
      </Drawer>
    </AdminPage>
  );
}
