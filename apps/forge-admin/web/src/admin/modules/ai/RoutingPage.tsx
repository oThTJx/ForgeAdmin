import {
  ExperimentOutlined,
  ReloadOutlined,
  SaveOutlined,
} from "@ant-design/icons";
import {
  Alert,
  App,
  Button,
  Card,
  Input,
  InputNumber,
  Select,
  Space,
  Table,
  Tag,
  Typography,
} from "antd";
import { useEffect, useMemo, useState } from "react";
import { AdminPage } from "@/components/AdminPage";
import { useTranslation } from "react-i18next";
import { adminApi } from "@/forge-client";
import { PURPOSE_ORDER, type AiResolveResult } from "./types";
import { TableSkeleton } from "../../../components/skeletons";
import { useAiPolicy } from "./useAiPolicy";

type RouteRow = {
  purpose: string;
  model: string | undefined;
  fallback: string[];
};

export function RoutingPage() {
  const { t } = useTranslation();
  const { message } = App.useApp();
  const { policy, loading, initialLoading, saving, reload, saveRouting } = useAiPolicy();
  const [draft, setDraft] = useState<Record<string, string>>({});
  const [fallbackDraft, setFallbackDraft] = useState<Record<string, string[]>>({});
  const [defaultModel, setDefaultModel] = useState<string | undefined>();
  const [gatewayUrl, setGatewayUrl] = useState<string | undefined>();
  const [limitsDraft, setLimitsDraft] = useState<{
    max_cost_per_run_micros: number;
    max_tokens_per_call: number;
  }>({ max_cost_per_run_micros: 5_000_000, max_tokens_per_call: 8192 });
  const [resolvePurpose, setResolvePurpose] = useState("tool_use");
  const [resolveResult, setResolveResult] = useState<AiResolveResult | null>(null);
  const [resolving, setResolving] = useState(false);

  useEffect(() => {
    if (!policy) return;
    setDraft({ ...policy.purposes });
    setFallbackDraft(
      Object.fromEntries(Object.entries(policy.fallback).map(([k, v]) => [k, [...v]])),
    );
    setDefaultModel(policy.default ?? undefined);
    setGatewayUrl(policy.gateway_url ?? undefined);
    setLimitsDraft(
      policy.limits ?? { max_cost_per_run_micros: 5_000_000, max_tokens_per_call: 8192 },
    );
  }, [policy]);

  const purposes = useMemo(() => {
    const catalog = policy?.purposes_catalog?.length
      ? policy.purposes_catalog
      : [...PURPOSE_ORDER];
    const extra = Object.keys(policy?.purposes ?? {}).filter((p) => !catalog.includes(p));
    return [...catalog, ...extra];
  }, [policy]);

  const modelOptions = useMemo(
    () =>
      (policy?.models ?? []).map((m) => ({
        label: `${m.id} (${m.provider})`,
        value: m.id,
      })),
    [policy?.models],
  );

  const rows: RouteRow[] = purposes.map((purpose) => ({
    purpose,
    model: draft[purpose],
    fallback: fallbackDraft[purpose] ?? [],
  }));

  const columns = [
    {
      title: t("ai.purpose"),
      dataIndex: "purpose",
      key: "purpose",
      width: 140,
      render: (v: string) => <Typography.Text code>{v}</Typography.Text>,
    },
    {
      title: t("ai.primaryModel"),
      key: "model",
      render: (_: unknown, row: RouteRow) => (
        <Select
          allowClear
          style={{ width: "100%", maxWidth: 360 }}
          options={modelOptions}
          value={row.model}
          placeholder={t("ai.inheritDefault")}
          onChange={(v) =>
            setDraft((prev) => {
              const next = { ...prev };
              if (!v) delete next[row.purpose];
              else next[row.purpose] = v;
              return next;
            })
          }
        />
      ),
    },
    {
      title: t("ai.fallbackModels"),
      key: "fallback",
      render: (_: unknown, row: RouteRow) => (
        <Select
          mode="multiple"
          allowClear
          style={{ width: "100%" }}
          options={modelOptions.filter((o) => o.value !== row.model)}
          value={row.fallback}
          placeholder={t("ai.fallbackHint")}
          onChange={(v) =>
            setFallbackDraft((prev) => ({
              ...prev,
              [row.purpose]: v,
            }))
          }
        />
      ),
    },
  ];

  return (
    <AdminPage
      title={t("ai.routingTitle")}
      subtitle={t("ai.routingHint")}
      extra={
        <Space wrap>
          <Button icon={<ReloadOutlined />} onClick={() => void reload()}>
            {t("common.refresh")}
          </Button>
          <Button
            type="primary"
            icon={<SaveOutlined />}
            loading={saving}
            disabled={!policy || !defaultModel}
            onClick={async () => {
              if (!policy || !defaultModel) return;
              const fallback: Record<string, string[]> = {};
              for (const [k, list] of Object.entries(fallbackDraft)) {
                if (list.length) fallback[k] = list;
              }
              await saveRouting({
                default: defaultModel,
                gateway_url: gatewayUrl ?? null,
                purposes: draft,
                fallback,
                limits: limitsDraft,
              });
            }}
          >
            {t("common.save")}
          </Button>
        </Space>
      }
    >
      <Alert type="info" showIcon style={{ marginBottom: 16 }} message={t("ai.routingInfo")} />

      <Card size="small" title={t("ai.limits")} style={{ marginBottom: 16 }}>
        <Space wrap size="large">
          <div>
            <Typography.Text type="secondary">{t("ai.defaultModel")}</Typography.Text>
            <div>
              <Select
                style={{ width: 280 }}
                options={modelOptions}
                value={defaultModel}
                onChange={setDefaultModel}
              />
            </div>
          </div>
          <div>
            <Typography.Text type="secondary">{t("ai.gatewayUrl")}</Typography.Text>
            <div>
              <Input
                allowClear
                style={{ width: 320 }}
                placeholder="https://litellm.example/v1"
                value={gatewayUrl}
                onChange={(e) => setGatewayUrl(e.target.value || undefined)}
              />
            </div>
          </div>
          <div>
            <Typography.Text type="secondary">{t("ai.maxCostMicros")}</Typography.Text>
            <div>
              <InputNumber
                min={0}
                style={{ width: 200 }}
                value={limitsDraft.max_cost_per_run_micros}
                onChange={(v) =>
                  setLimitsDraft((prev) => ({
                    ...prev,
                    max_cost_per_run_micros: Number(v) || 0,
                  }))
                }
              />
            </div>
          </div>
          <div>
            <Typography.Text type="secondary">{t("ai.maxTokens")}</Typography.Text>
            <div>
              <InputNumber
                min={0}
                style={{ width: 200 }}
                value={limitsDraft.max_tokens_per_call}
                onChange={(v) =>
                  setLimitsDraft((prev) => ({
                    ...prev,
                    max_tokens_per_call: Number(v) || 0,
                  }))
                }
              />
            </div>
          </div>
        </Space>
      </Card>

      {initialLoading ? (
        <div className="fa-card fa-table-card">
          <TableSkeleton rows={6} columns={5} />
        </div>
      ) : (
      <Table
        rowKey="purpose"
        loading={loading}
        dataSource={rows}
        columns={columns}
        pagination={false}
        style={{ marginBottom: 16 }}
      />
      )}

      <Card
        size="small"
        title={t("ai.resolveTitle")}
        extra={
          <Space>
            <Select
              style={{ width: 160 }}
              value={resolvePurpose}
              options={purposes.map((p) => ({ label: p, value: p }))}
              onChange={setResolvePurpose}
            />
            <Button
              icon={<ExperimentOutlined />}
              loading={resolving}
              onClick={async () => {
                setResolving(true);
                try {
                  const data = (await adminApi.ai.resolve({
                    purpose: resolvePurpose,
                    need_tools: resolvePurpose === "tool_use",
                  })) as AiResolveResult;
                  setResolveResult(data);
                } catch (e) {
                  message.error(e instanceof Error ? e.message : String(e));
                } finally {
                  setResolving(false);
                }
              }}
            >
              {t("ai.resolve")}
            </Button>
          </Space>
        }
      >
        {resolveResult ? (
          resolveResult.ok ? (
            <Space direction="vertical">
              <Typography.Text>
                {t("ai.resolveOk")}:{" "}
                <Typography.Text code>{resolveResult.model}</Typography.Text> @{" "}
                <Typography.Text code>{resolveResult.provider}</Typography.Text>
              </Typography.Text>
              {resolveResult.capabilities ? (
                <Space wrap>
                  {Object.entries(resolveResult.capabilities).map(([k, v]) =>
                    v ? <Tag key={k}>{k}</Tag> : null,
                  )}
                </Space>
              ) : null}
            </Space>
          ) : (
            <Typography.Text type="danger">
              {resolveResult.error ?? t("ai.resolveFail")}
            </Typography.Text>
          )
        ) : (
          <Typography.Text type="secondary">{t("ai.resolveHint")}</Typography.Text>
        )}
      </Card>
    </AdminPage>
  );
}
