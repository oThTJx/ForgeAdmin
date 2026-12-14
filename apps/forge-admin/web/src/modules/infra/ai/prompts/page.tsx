import {
  DeleteOutlined,
  EditOutlined,
  FileTextOutlined,
  PlusOutlined,
  ReloadOutlined,
} from "@ant-design/icons";
import { useTenantUiPolicy } from "@/core/auth/tenant-mode";
import { DIALOG_WIDTHS } from "@/core/platform/dialogs";
import { adminQueryKeys } from "@/core/query/keys";
import { queryPolicy } from "@/core/query/policies";
import { AdminPage } from "@/ui/AdminPage";
import { responsiveTableCell } from "@/ui/responsiveTableCell";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { App, Button, Drawer, Form, Input, Popconfirm, Space, Table, Tag } from "antd";
import { useEffect, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { useNavigate } from "react-router";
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
import { nextPromptKey } from "../presets";
import {
  mergePromptVariables,
  nextPromptVersionId,
  type PromptVariableDraft,
} from "../promptPreview";
import { PromptVersionEditor } from "../PromptVersionEditor";
import { invalidateAiOverview, invalidateAiPrompts } from "../query";
import type { AiPromptRecord, AiPromptVersion } from "../types";

type PromptForm = {
  display_name: string;
};

const DEFAULT_DRAFT_MESSAGES = [
  { role: "system", content: "You are a helpful assistant. User: {{name}}" },
];

function deriveVariables(
  versions: AiPromptVersion[],
  previous: PromptVariableDraft[] = [],
): PromptVariableDraft[] {
  const messages = versions.flatMap((version) => version.messages ?? []);
  return mergePromptVariables(messages, previous);
}

export default function PromptsPage() {
  const { t } = useTranslation();
  const { message, modal } = App.useApp();
  const tenantUi = useTenantUiPolicy();
  const readOnlyShared = tenantUi.mode === "required" && !tenantUi.isPlatformAdmin;
  const navigate = useNavigate();
  const queryClient = useQueryClient();
  const [form] = Form.useForm<PromptForm>();
  const [open, setOpen] = useState(false);
  const [detail, setDetail] = useState<AiPromptRecord | null>(null);
  const [activeVersionId, setActiveVersionId] = useState<string | null>(null);
  const [draftMessages, setDraftMessages] = useState<
    Array<{ role: string; content: string }>
  >([]);
  const [draftVariables, setDraftVariables] = useState<PromptVariableDraft[]>([]);

  const promptsQuery = useQuery({
    queryKey: adminQueryKeys.ai.prompts(),
    queryFn: async () => {
      const res = await aiAdminApi.listPrompts();
      return res.items;
    },
    ...queryPolicy.page,
  });

  const routesQuery = useQuery({
    queryKey: adminQueryKeys.ai.routes(),
    queryFn: async () => {
      const res = await aiAdminApi.listRoutes();
      return res.items;
    },
    ...queryPolicy.reference,
  });

  useEffect(() => {
    setDraftVariables((previous) => mergePromptVariables(draftMessages, previous));
  }, [draftMessages]);

  const existingKeys = useMemo(
    () => new Set((promptsQuery.data ?? []).map((prompt) => prompt.key)),
    [promptsQuery.data],
  );

  const openCreate = () => {
    form.setFieldsValue({ display_name: "" });
    setOpen(true);
  };

  const openDetail = (row: AiPromptRecord) => {
    setDetail(row);
    const first =
      row.versions?.find((version) => version.version_id === row.active_version) ??
      row.versions?.[0];
    setActiveVersionId(first?.version_id ?? null);
    const messages = first?.messages ?? [];
    setDraftMessages(messages);
    setDraftVariables(
      row.variables?.length
        ? row.variables
        : deriveVariables(row.versions ?? [], []),
    );
  };

  const saveMutation = useMutation({
    mutationFn: async (values: PromptForm) => {
      const displayName = values.display_name.trim();
      if (!displayName) {
        throw new Error(t("ai.promptDisplayNameRequired"));
      }
      const key = nextPromptKey(displayName, existingKeys);
      if (existingKeys.has(key)) {
        throw new Error(t("ai.promptKeyExists"));
      }
      const versions = [
        {
          version_id: "v1",
          status: "draft",
          content_hash: "",
          messages: DEFAULT_DRAFT_MESSAGES,
        },
      ] satisfies AiPromptVersion[];
      const body: AiPromptRecord = {
        key,
        display_name: displayName,
        active_version: null,
        variables: deriveVariables(versions, []),
        versions,
      };
      await aiAdminApi.upsertPrompt(body);
      return body;
    },
    onSuccess: async (body) => {
      message.success(t("common.saved"));
      setOpen(false);
      form.resetFields();
      await Promise.all([
        invalidateAiPrompts(queryClient),
        invalidateAiOverview(queryClient),
      ]);
      openDetail(body);
    },
    onError: (err: Error) => message.error(err.message),
  });

  const persistMutation = useMutation({
    mutationFn: async () => {
      if (!detail) return;
      const displayName = detail.display_name.trim();
      if (!displayName) {
        throw new Error(t("ai.promptDisplayNameRequired"));
      }
      const editingDraft = activeVersion?.status === "draft";
      if (editingDraft && draftMessages.length === 0) {
        throw new Error(t("ai.emptyPromptMessages"));
      }
      const versions = (detail.versions ?? []).map((version) =>
        editingDraft && version.version_id === activeVersionId
          ? { ...version, messages: draftMessages }
          : version,
      );
      const body: AiPromptRecord = {
        ...detail,
        display_name: displayName,
        variables: deriveVariables(versions, draftVariables),
        versions,
      };
      await aiAdminApi.upsertPrompt(body);
      return body;
    },
    onSuccess: async (body) => {
      if (!body) return;
      message.success(t("common.saved"));
      setDetail({ ...body, display_name: body.display_name.trim() });
      await invalidateAiPrompts(queryClient, body.key);
    },
    onError: (err: Error) => message.error(err.message),
  });

  const addVersionMutation = useMutation({
    mutationFn: async () => {
      if (!detail) return;
      const versionId = nextPromptVersionId(
        (detail.versions ?? []).map((version) => version.version_id),
      );
      const seed =
        detail.versions?.find((version) => version.version_id === detail.active_version)
          ?.messages ??
        detail.versions?.[0]?.messages ??
        DEFAULT_DRAFT_MESSAGES;
      const versions = [
        ...(detail.versions ?? []),
        {
          version_id: versionId,
          status: "draft",
          content_hash: "",
          messages: seed.map((message) => ({ ...message })),
        },
      ];
      const body: AiPromptRecord = {
        ...detail,
        variables: deriveVariables(versions, draftVariables),
        versions,
      };
      await aiAdminApi.upsertPrompt(body);
      return { body, versionId };
    },
    onSuccess: async (result) => {
      if (!result) return;
      message.success(t("common.saved"));
      setDetail(result.body);
      setActiveVersionId(result.versionId);
      const version = result.body.versions.find(
        (candidate) => candidate.version_id === result.versionId,
      );
      const messages = version?.messages ?? DEFAULT_DRAFT_MESSAGES;
      setDraftMessages(messages);
      setDraftVariables(
        mergePromptVariables(messages, result.body.variables ?? draftVariables),
      );
      await invalidateAiPrompts(queryClient, result.body.key);
    },
    onError: (err: Error) => message.error(err.message),
  });

  const deleteMutation = useMutation({
    mutationFn: (key: string) => aiAdminApi.deletePrompt(key),
    onSuccess: async (_data, key) => {
      message.success(t("common.deleted"));
      if (detail?.key === key) {
        setDetail(null);
        setActiveVersionId(null);
      }
      await Promise.all([
        invalidateAiPrompts(queryClient),
        invalidateAiOverview(queryClient),
      ]);
    },
    onError: (err: Error) => message.error(err.message),
  });

  const publishMutation = useMutation({
    mutationFn: async () => {
      if (!detail || !activeVersionId) throw new Error("missing version");
      if (draftMessages.length === 0) {
        throw new Error(t("ai.emptyPromptMessages"));
      }
      // Persist latest draft content before publish so operators don't lose edits.
      const versions = (detail.versions ?? []).map((version) =>
        version.version_id === activeVersionId
          ? { ...version, messages: draftMessages }
          : version,
      );
      await aiAdminApi.upsertPrompt({
        ...detail,
        variables: deriveVariables(versions, draftVariables),
        versions,
      });
      await aiAdminApi.publishPrompt(detail.key, activeVersionId);
    },
    onSuccess: async () => {
      message.success(t("ai.published"));
      if (detail) await invalidateAiPrompts(queryClient, detail.key);
      const refreshed = await aiAdminApi.listPrompts();
      const next = refreshed.items.find((prompt) => prompt.key === detail?.key);
      if (next) {
        setDetail(next);
        const version = next.versions?.find(
          (candidate) => candidate.version_id === activeVersionId,
        );
        if (version) {
          setDraftMessages(version.messages);
          setDraftVariables(mergePromptVariables(version.messages, draftVariables));
        }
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
  const promptBindingCount = (routesQuery.data ?? []).filter((route) =>
    Boolean(route.prompt_binding?.prompt_key),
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
            {t("common.refresh")}
          </Button>
          <Button type="primary" icon={<PlusOutlined />} disabled={readOnlyShared} onClick={openCreate}>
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
                    <Button type="primary" disabled={readOnlyShared} onClick={openCreate}>
                      {t("ai.addPrompt")}
                    </Button>
                  }
                />
              ),
            }}
            columns={[
              {
                title: t("ai.displayName"),
                dataIndex: "display_name",
                onCell: responsiveTableCell(t("ai.displayName")),
                render: (_: string, row: AiPromptRecord) => {
                  const active = row.versions?.find(
                    (version) => version.version_id === row.active_version,
                  );
                  return (
                    <AiEntityIdentity
                      title={row.display_name}
                      subtitle={<AiCodeValue>{row.key}</AiCodeValue>}
                      meta={
                        <AiStatusTag
                          status={
                            active?.status ??
                            (row.active_version ? "published" : "draft")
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
                title: t("common.operations"),
                key: "actions",
                onCell: responsiveTableCell(t("common.operations")),
                render: (_: unknown, row: AiPromptRecord) => (
                  <Space size={4}>
                    <Button
                      type="link"
                      size="small"
                      icon={<EditOutlined aria-hidden />}
                      data-testid={`prompt-open-${row.key}`}
                      onClick={() => openDetail(row)}
                    >
                      {t("common.edit")}
                    </Button>
                    <Popconfirm
                      title={t("ai.deletePromptConfirm")}
                      okText={t("common.delete")}
                      cancelText={t("common.cancel")}
                      disabled={readOnlyShared}
                      onConfirm={() => deleteMutation.mutate(row.key)}
                    >
                      <Button
                        type="link"
                        size="small"
                        danger
                        icon={<DeleteOutlined aria-hidden />}
                        disabled={readOnlyShared}
                        loading={
                          deleteMutation.isPending &&
                          deleteMutation.variables === row.key
                        }
                      >
                        {t("common.delete")}
                      </Button>
                    </Popconfirm>
                  </Space>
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
        size={DIALOG_WIDTHS.formDrawer}
        destroyOnHidden
        extra={
          <Button
            type="primary"
            loading={saveMutation.isPending}
            onClick={() => form.submit()}
          >
            {t("common.save")}
          </Button>
        }
      >
        <Form
          form={form}
          layout="vertical"
          onFinish={(values) => saveMutation.mutate(values)}
          requiredMark="optional"
        >
          <AiSection title={t("ai.sectionIdentity")} description={t("ai.promptIdentityHint")}>
            <Form.Item
              name="display_name"
              label={t("ai.displayName")}
              extra={t("ai.promptDisplayNameHint")}
              rules={[{ required: true }]}
            >
              <Input data-testid="prompt-display-name" placeholder={t("ai.promptDisplayNamePlaceholder")} />
            </Form.Item>
          </AiSection>
        </Form>
      </Drawer>

      <Drawer
        title={detail?.display_name ?? ""}
        open={Boolean(detail)}
        onClose={() => {
          setDetail(null);
          setActiveVersionId(null);
        }}
        size={DIALOG_WIDTHS.formDrawerWide}
        destroyOnHidden
        extra={
          detail ? (
            <Space>
              <Button
                data-testid="prompt-drawer-save"
                loading={persistMutation.isPending}
                disabled={readOnlyShared}
                onClick={() => persistMutation.mutate()}
              >
                {activeVersion?.status === "draft" ? t("ai.saveDraft") : t("common.save")}
              </Button>
              {activeVersion?.status === "draft" ? (
                <Button
                  type="primary"
                  data-testid="prompt-drawer-publish"
                  loading={publishMutation.isPending}
                  disabled={readOnlyShared}
                  onClick={() => {
                    modal.confirm({
                      title: t("ai.publishConfirmTitle"),
                      content: t("ai.publishConfirmBody"),
                      okText: t("ai.publishPrompt"),
                      cancelText: t("common.cancel"),
                      onOk: () => publishMutation.mutateAsync(),
                    });
                  }}
                >
                  {t("ai.publishPrompt")}
                </Button>
              ) : null}
            </Space>
          ) : null
        }
      >
        {detail ? (
          <Space orientation="vertical" style={{ width: "100%" }} size="large">
            <AiSection title={t("ai.sectionIdentity")} description={t("ai.promptIdentityHint")}>
              <Form layout="vertical" requiredMark="optional">
                <Form.Item label={t("ai.displayName")} rules={[{ required: true }]}>
                  <Input
                    data-testid="prompt-detail-display-name"
                    value={detail.display_name}
                    onChange={(event) =>
                      setDetail({ ...detail, display_name: event.target.value })
                    }
                  />
                </Form.Item>
                <Form.Item label={t("ai.promptKey")}>
                  <AiCodeValue>{detail.key}</AiCodeValue>
                </Form.Item>
              </Form>
            </AiSection>
            <div className="fa-ai-detail-summary">
              <div className="fa-ai-detail-stat">
                <span>{t("ai.activeVersion")}</span>
                <strong>{detail.active_version ?? "—"}</strong>
              </div>
              <div className="fa-ai-detail-stat">
                <span>{t("ai.routeBindings")}</span>
                <strong>{bindings.length}</strong>
              </div>
            </div>
            <AiSection
              title={t("ai.sectionBindings")}
              description={t("ai.promptBindingsHint")}
            >
              <div className="fa-ai-tabs" data-testid="prompt-route-bindings">
                {bindings.length === 0 ? (
                  <span>—</span>
                ) : (
                  bindings.map((route) => (
                    <Tag
                      key={route.key}
                      style={{ cursor: "pointer" }}
                      onClick={() => navigate("/system/infra/ai/routes")}
                    >
                      {route.display_name}
                    </Tag>
                  ))
                )}
              </div>
            </AiSection>
            <AiSection
              title={t("ai.promptVersion")}
              description={t("ai.promptsHint")}
              extra={
                <Button
                  icon={<PlusOutlined />}
                  loading={addVersionMutation.isPending}
                  data-testid="prompt-add-version"
                  disabled={readOnlyShared}
                  onClick={() => addVersionMutation.mutate()}
                >
                  {t("ai.addPromptVersion")}
                </Button>
              }
            >
              <div className="fa-ai-tabs">
                {(detail.versions ?? []).map((version) => (
                  <Button
                    key={version.version_id}
                    type={version.version_id === activeVersionId ? "primary" : "default"}
                    onClick={() => {
                      setActiveVersionId(version.version_id);
                      setDraftMessages(version.messages);
                      setDraftVariables(mergePromptVariables(version.messages, draftVariables));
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
                variables={draftVariables}
                locked={readOnlyShared}
                canPublish
                onChangeMessages={setDraftMessages}
                onChangeVariables={setDraftVariables}
                onPublish={() => publishMutation.mutateAsync()}
                onSaveDraft={
                  activeVersion.status === "draft"
                    ? async () => {
                        await persistMutation.mutateAsync();
                      }
                    : undefined
                }
                savePending={persistMutation.isPending}
              />
            ) : null}
          </Space>
        ) : null}
      </Drawer>
    </AdminPage>
  );
}
