import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  Alert,
  App,
  Button,
  Card,
  Form,
  Input,
  InputNumber,
  Modal,
  Popconfirm,
  Select,
  Space,
  Switch,
  Table,
  Tabs,
  Tag,
} from "antd";
import type { ColumnsType } from "antd/es/table";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import { useIdentity } from "@/core/auth/identity";
import { DIALOG_WIDTHS } from "@/core/platform/dialogs";
import { formatDateTime } from "@/core/platform/format";
import { statusLabel, statusOptions } from "@/core/platform/status";
import { adminQueryKeys } from "@/core/query/keys";
import { adminApi, distributionApi } from "@/runtime/forge-client";
import type {
  CommissionRecord,
  DistributorAdminView,
  DistributionCatalogInput,
  DistributionCatalogRule,
  DistributionLevel,
  DistributionLevelInput,
  DistributionRuleInput,
  RegionAgent,
  RegionAgentInput,
  Withdrawal,
} from "@/core/http/distribution-api";
import { useMemberLabels, type MemberRow } from "@/core/crud/use-member-labels";
import { AdminPage } from "@/ui/AdminPage";

function can(permissions: readonly string[], code: string): boolean {
  return permissions.includes("*") || permissions.includes(code);
}

function kindLabel(t: (key: string) => string, kind: string): string {
  return t(`distribution.kind_${kind}`);
}

function money(cents: number | null | undefined): string {
  return ((cents ?? 0) / 100).toFixed(2);
}

function statusColor(status: string): string | undefined {
  switch (status) {
    case "active":
    case "available":
    case "approved":
    case "paid":
      return "green";
    case "frozen":
    case "pending":
      return "gold";
    case "rejected":
    case "cancelled":
    case "disabled":
      return "red";
    default:
      return undefined;
  }
}

export default function DistributionPage() {
  const { t } = useTranslation();
  const { message } = App.useApp();
  const queryClient = useQueryClient();
  const permissions = useIdentity().data?.permissions ?? [];
  const canManage = can(permissions, "distribution.manage");
  const canReadMembers = can(permissions, "member.read");
  const [tab, setTab] = useState("distributors");
  const [distributorQuery, setDistributorQuery] = useState("");
  const [distributorMemberIds, setDistributorMemberIds] = useState<string[]>([]);
  const [withdrawalStatus, setWithdrawalStatus] = useState("");
  const [commissionStatus, setCommissionStatus] = useState("");
  const [catalogSource, setCatalogSource] = useState("mall");
  const [catalogKind, setCatalogKind] = useState("");
  const [catalogEditor, setCatalogEditor] = useState<
    DistributionCatalogRule | null | undefined
  >(undefined);
  const [ruleForm] = Form.useForm<DistributionRuleInput>();
  const [catalogForm] = Form.useForm<DistributionCatalogInput>();
  const [levelEditor, setLevelEditor] = useState<
    DistributionLevel | null | undefined
  >(undefined);
  const [levelTarget, setLevelTarget] = useState<DistributorAdminView | null>(null);
  const [regionEditor, setRegionEditor] = useState<RegionAgent | null | undefined>(undefined);
  const [commissionKind, setCommissionKind] = useState("");
  const [paying, setPaying] = useState<Withdrawal | null>(null);
  const [levelForm] = Form.useForm<DistributionLevelInput>();
  const [regionForm] = Form.useForm<RegionAgentInput>();
  const [assignForm] = Form.useForm<{ level_id?: string }>();
  const [payForm] = Form.useForm<{ external_ref: string }>();

  const ruleQuery = useQuery({
    queryKey: adminQueryKeys.distribution.rule(),
    queryFn: distributionApi.rule,
  });
  const levelsQuery = useQuery({
    queryKey: adminQueryKeys.distribution.levels(),
    queryFn: distributionApi.levels,
  });
  const regionAgentsQuery = useQuery({
    queryKey: adminQueryKeys.distribution.regionAgents(),
    queryFn: () => distributionApi.regionAgents(),
  });
  const distributorsQuery = useQuery({
    queryKey: adminQueryKeys.distribution.distributors({
      q: distributorQuery,
      memberIds: distributorMemberIds,
    }),
    queryFn: () =>
      distributionApi.distributors({
        q: distributorQuery || undefined,
        member_ids: distributorMemberIds.length
          ? distributorMemberIds.join(",")
          : undefined,
        pageSize: 100,
      }),
  });
  const catalogQuery = useQuery({
    queryKey: adminQueryKeys.distribution.catalog({
      source: catalogSource,
      kind: catalogKind,
    }),
    queryFn: () =>
      distributionApi.catalog({
        source_module: catalogSource || undefined,
        subject_kind: catalogKind || undefined,
        pageSize: 500,
      }),
  });
  const commissionsQuery = useQuery({
    queryKey: adminQueryKeys.distribution.commissions({
      status: commissionStatus,
      kind: commissionKind,
    }),
    queryFn: () =>
      distributionApi.commissions({
        status: commissionStatus || undefined,
        kind: commissionKind || undefined,
        pageSize: 1000,
      }),
  });
  const withdrawalsQuery = useQuery({
    queryKey: adminQueryKeys.distribution.withdrawals({ status: withdrawalStatus }),
    queryFn: () =>
      distributionApi.withdrawals({
        status: withdrawalStatus || undefined,
        pageSize: 1000,
      }),
  });
  const levels = levelsQuery.data?.data ?? [];
  const levelName = (id?: string | null) =>
    levels.find((row) => row.id === id)?.name ?? "-";
  const distributors = distributorsQuery.data?.data ?? [];
  const catalogRules = catalogQuery.data?.data ?? [];
  const regionAgents = regionAgentsQuery.data?.data ?? [];
  const commissions = commissionsQuery.data?.data ?? [];
  const withdrawals = withdrawalsQuery.data?.data ?? [];
  const rule = ruleQuery.data?.data;

  const memberLabels = useMemberLabels([
    ...distributors.flatMap((row) => [
      row.distributor.member_id,
      row.distributor.inviter_id,
    ]),
    ...commissions.flatMap((row) => [row.receiver_id, row.buyer_id]),
    ...withdrawals.map((row) => row.member_id),
    ...regionAgents.map((row) => row.member_id),
  ]);
  const memberLabel = (id?: string | null) => (id ? memberLabels.get(id) ?? id : "-");

  const [searching, setSearching] = useState(false);
  const searchDistributors = async (keyword: string) => {
    const term = keyword.trim();
    let ids: string[] = [];
    if (term && canReadMembers) {
      setSearching(true);
      try {
        const res = await adminApi.members.list<MemberRow>({ q: term, pageSize: 20 });
        ids = (res.data ?? []).map((member) => member.id);
      } catch {
        // Fall back to the invite-code / member-id search.
      } finally {
        setSearching(false);
      }
    }
    setDistributorQuery(term);
    setDistributorMemberIds(ids);
  };

  const invalidate = () =>
    queryClient.invalidateQueries({ queryKey: adminQueryKeys.distribution.all() });
  const saveRule = useMutation({
    mutationFn: (body: DistributionRuleInput) => distributionApi.saveRule(body),
    onSuccess: async () => {
      message.success(t("distribution.saved"));
      await invalidate();
    },
    onError: (error: unknown) => message.error(String(error)),
  });
  const saveCatalog = useMutation({
    mutationFn: (body: DistributionCatalogInput) => distributionApi.saveCatalog(body),
    onSuccess: async () => {
      message.success(t("distribution.saved"));
      setCatalogEditor(undefined);
      await invalidate();
    },
    onError: (error: unknown) => message.error(String(error)),
  });
  const deleteCatalog = useMutation({
    mutationFn: (row: DistributionCatalogRule) =>
      distributionApi.deleteCatalog({
        source_module: row.source_module,
        subject_kind: row.subject_kind,
        subject_id: row.subject_id,
        level_id: row.level_id ?? undefined,
      }),
    onSuccess: async () => {
      message.success(t("distribution.saved"));
      await invalidate();
    },
    onError: (error: unknown) => message.error(String(error)),
  });
  const openCatalogEditor = (row?: DistributionCatalogRule) => {
    catalogForm.resetFields();
    catalogForm.setFieldsValue(
      row
        ? {
            source_module: row.source_module,
            subject_kind: row.subject_kind,
            subject_id: row.subject_id,
            level_id: row.level_id ?? undefined,
            enabled: row.enabled,
            mode: row.mode,
            first_bps: row.first_bps ?? null,
            second_bps: row.second_bps ?? null,
            first_cents: row.first_cents ?? null,
            second_cents: row.second_cents ?? null,
          }
        : {
            source_module: catalogSource || "mall",
            subject_kind: "sku",
            enabled: true,
            mode: "inherit",
            first_bps: null,
            second_bps: null,
            first_cents: null,
            second_cents: null,
          },
    );
    setCatalogEditor(row ?? null);
  };
  const saveRegion = useMutation({
    mutationFn: (body: RegionAgentInput) => distributionApi.saveRegionAgent(body),
    onSuccess: async () => {
      message.success(t("distribution.saved"));
      setRegionEditor(undefined);
      await invalidate();
    },
    onError: (error: unknown) => message.error(String(error)),
  });
  const deleteRegion = useMutation({
    mutationFn: (id: string) => distributionApi.deleteRegionAgent(id),
    onSuccess: async () => {
      message.success(t("distribution.saved"));
      await invalidate();
    },
    onError: (error: unknown) => message.error(String(error)),
  });
  const reevaluateLevel = useMutation({
    mutationFn: (memberId: string) => distributionApi.reevaluateDistributorLevel(memberId),
    onSuccess: async () => {
      message.success(t("distribution.saved"));
      await invalidate();
    },
    onError: (error: unknown) => message.error(String(error)),
  });
  const openRegionEditor = (row?: RegionAgent) => {
    regionForm.resetFields();
    regionForm.setFieldsValue(
      row
        ? {
            id: row.id,
            region_level: row.region_level,
            region_code: row.region_code,
            member_id: row.member_id,
            enabled: row.enabled,
            mode: row.mode ?? null,
            bps: row.bps ?? null,
            cents: row.cents ?? null,
          }
        : {
            region_level: "province",
            region_code: "",
            member_id: "",
            enabled: true,
            mode: null,
            bps: null,
            cents: null,
          },
    );
    setRegionEditor(row ?? null);
  };
  const saveLevel = useMutation({
    mutationFn: (body: DistributionLevelInput) => distributionApi.saveLevel(body),
    onSuccess: async () => {
      message.success(t("distribution.saved"));
      setLevelEditor(undefined);
      await invalidate();
    },
    onError: (error: unknown) => message.error(String(error)),
  });
  const deleteLevel = useMutation({
    mutationFn: (id: string) => distributionApi.deleteLevel(id),
    onSuccess: async () => {
      message.success(t("distribution.saved"));
      await invalidate();
    },
    onError: (error: unknown) => message.error(String(error)),
  });
  const assignLevel = useMutation({
    mutationFn: ({ memberId, levelId }: { memberId: string; levelId?: string }) =>
      distributionApi.setDistributorLevel(memberId, levelId),
    onSuccess: async () => {
      message.success(t("distribution.saved"));
      setLevelTarget(null);
      await invalidate();
    },
    onError: (error: unknown) => message.error(String(error)),
  });
  const clearLevel = useMutation({
    mutationFn: (memberId: string) => distributionApi.clearDistributorLevel(memberId),
    onSuccess: async () => {
      message.success(t("distribution.saved"));
      await invalidate();
    },
    onError: (error: unknown) => message.error(String(error)),
  });
  const openLevelEditor = (row?: DistributionLevel) => {
    levelForm.resetFields();
    levelForm.setFieldsValue(
      row
        ? {
            id: row.id,
            name: row.name,
            rank: row.rank,
            enabled: row.enabled,
            is_default: row.is_default,
            first_bps: row.first_bps ?? null,
            second_bps: row.second_bps ?? null,
            first_cents: row.first_cents ?? null,
            second_cents: row.second_cents ?? null,
            self_bps: row.self_bps ?? null,
            self_cents: row.self_cents ?? null,
            invite_reward_cents: row.invite_reward_cents ?? null,
            min_commission_cents: row.min_commission_cents ?? null,
            min_team_sales_cents: row.min_team_sales_cents ?? null,
            min_direct_invites: row.min_direct_invites ?? null,
            min_team_size: row.min_team_size ?? null,
          }
        : {
            name: "",
            rank: levels.length + 1,
            enabled: true,
            is_default: levels.length === 0,
            first_bps: null,
            second_bps: null,
            first_cents: null,
            second_cents: null,
            self_bps: null,
            self_cents: null,
            invite_reward_cents: null,
            min_commission_cents: null,
            min_team_sales_cents: null,
            min_direct_invites: null,
            min_team_size: null,
          },
    );
    setLevelEditor(row ?? null);
  };
  const decide = useMutation({
    mutationFn: ({
      id,
      approve,
      note,
    }: {
      id: string;
      approve: boolean;
      note?: string;
    }) => distributionApi.decideWithdrawal(id, approve, note),
    onSuccess: async () => {
      message.success(t("distribution.saved"));
      await invalidate();
    },
    onError: (error: unknown) => message.error(String(error)),
  });
  const pay = useMutation({
    mutationFn: ({ id, ref }: { id: string; ref: string }) =>
      distributionApi.payWithdrawal(id, ref),
    onSuccess: async () => {
      message.success(t("distribution.saved"));
      await invalidate();
    },
    onError: (error: unknown) => message.error(String(error)),
  });

  const distributorColumns: ColumnsType<DistributorAdminView> = [
    {
      title: t("distribution.member"),
      key: "member",
      render: (_, row) => memberLabel(row.distributor.member_id),
    },
    { title: t("distribution.inviteCode"), dataIndex: ["distributor", "invite_code"] },
    {
      title: t("distribution.inviter"),
      key: "inviter",
      render: (_, row) => memberLabel(row.distributor.inviter_id),
    },
    { title: t("distribution.depth"), dataIndex: ["distributor", "depth"] },
    {
      title: t("distribution.available"),
      dataIndex: ["account", "available_cents"],
      render: (value: number) => money(value),
    },
    {
      title: t("distribution.frozen"),
      dataIndex: ["account", "frozen_cents"],
      render: (value: number) => money(value),
    },
    {
      title: t("distribution.withdrawn"),
      dataIndex: ["account", "withdrawn_cents"],
      render: (value: number) => money(value),
    },
    {
      title: t("distribution.level"),
      key: "level",
      render: (_, row) => (
        <Space size={4}>
          <Tag>{levelName(row.distributor.level_id)}</Tag>
          {row.distributor.level_manual ? <Tag color="gold">{t("distribution.locked")}</Tag> : null}
        </Space>
      ),
    },
    {
      title: t("distribution.joined"),
      dataIndex: ["distributor", "joined_at_unix_ms"],
      render: (value: number) => formatDateTime(value),
    },
    {
      title: t("distribution.actions"),
      key: "actions",
      render: (_, row) =>
        canManage ? (
          <Space size={0}>
            <Button
              type="link"
              onClick={() => {
                assignForm.resetFields();
                assignForm.setFieldsValue({ level_id: row.distributor.level_id ?? undefined });
                setLevelTarget(row);
              }}
            >
              {t("distribution.setLevel")}
            </Button>
            <Button
              type="link"
              onClick={() => reevaluateLevel.mutate(row.distributor.member_id)}
            >
              {t("distribution.reevaluate")}
            </Button>
            {row.distributor.level_manual ? (
              <Button
                type="link"
                onClick={() => clearLevel.mutate(row.distributor.member_id)}
              >
                {t("distribution.unlock")}
              </Button>
            ) : null}
          </Space>
        ) : null,
    },
  ];

  const commissionColumns: ColumnsType<CommissionRecord> = [
    { title: t("distribution.receiver"), dataIndex: "receiver_id", render: (v) => memberLabel(v) },
    { title: t("distribution.buyer"), dataIndex: "buyer_id", render: (v) => memberLabel(v) },
    { title: t("distribution.source"), key: "source", render: (_, row) => `${row.source_module}:${row.source_id}` },
    { title: t("distribution.product"), dataIndex: "product_id", render: (v) => v ?? "-" },
    { title: t("distribution.sku"), dataIndex: "sku_id", render: (v) => v ?? "-" },
    { title: t("distribution.kind"), dataIndex: "kind", render: (v) => kindLabel(t, v) },
    { title: t("distribution.tier"), dataIndex: "tier" },
    {
      title: t("distribution.mode"),
      dataIndex: "commission_mode",
      render: (v?: string | null) => (v ? t(`distribution.mode_${v}`) : "-"),
    },
    {
      title: t("distribution.base"),
      dataIndex: "base_cents",
      render: (value: number) => money(value),
    },
    {
      title: t("distribution.amount"),
      dataIndex: "amount_cents",
      render: (value: number) => money(value),
    },
    {
      title: t("distribution.bps"),
      dataIndex: "bps",
      render: (value: number) => `${value / 100}%`,
    },
    {
      title: t("distribution.status"),
      dataIndex: "status",
      render: (value: string) => <Tag color={statusColor(value)}>{statusLabel(t, "distribution", value)}</Tag>,
    },
    {
      title: t("distribution.availableAt"),
      dataIndex: "available_at_unix_ms",
      render: (value: number) => formatDateTime(value),
    },
  ];

  const catalogColumns: ColumnsType<DistributionCatalogRule> = [
    { title: t("distribution.sourceModule"), dataIndex: "source_module" },
    {
      title: t("distribution.level"),
      dataIndex: "level_id",
      render: (value?: string | null) =>
        value ? levelName(value) : t("distribution.allLevels"),
    },
    {
      title: t("distribution.mode"),
      dataIndex: "mode",
      render: (value: string) => t(`distribution.catalogMode_${value}`),
    },
    {
      title: t("distribution.subjectKind"),
      dataIndex: "subject_kind",
      render: (value: string) =>
        value === "sku" ? t("distribution.kindSku") : t("distribution.kindProduct"),
    },
    { title: t("distribution.subjectId"), dataIndex: "subject_id" },
    {
      title: t("distribution.catalogEnabled"),
      dataIndex: "enabled",
      render: (value: boolean) => (
        <Tag color={value ? "green" : "red"}>
          {value ? t("distribution.included") : t("distribution.excluded")}
        </Tag>
      ),
    },
    {
      title: t("distribution.firstBps"),
      dataIndex: "first_bps",
      render: (value?: number | null) => value ?? t("distribution.inherit"),
    },
    {
      title: t("distribution.secondBps"),
      dataIndex: "second_bps",
      render: (value?: number | null) => value ?? t("distribution.inherit"),
    },
    {
      title: t("distribution.updatedAt"),
      dataIndex: "updated_at_unix_ms",
      render: (value: number) => formatDateTime(value),
    },
    {
      title: t("distribution.actions"),
      key: "actions",
      render: (_, row) =>
        canManage ? (
          <Space size={0}>
            <Button type="link" onClick={() => openCatalogEditor(row)}>
              {t("distribution.edit")}
            </Button>
            <Popconfirm
              title={t("distribution.deleteConfirm")}
              onConfirm={() => deleteCatalog.mutate(row)}
            >
              <Button type="link" danger>
                {t("distribution.delete")}
              </Button>
            </Popconfirm>
          </Space>
        ) : null,
    },
  ];

  const withdrawalColumns: ColumnsType<Withdrawal> = [
    { title: t("distribution.member"), dataIndex: "member_id", render: (v) => memberLabel(v) },
    {
      title: t("distribution.amount"),
      dataIndex: "amount_cents",
      render: (value: number) => money(value),
    },
    {
      title: t("distribution.fee"),
      dataIndex: "fee_cents",
      render: (value: number) => money(value),
    },
    {
      title: t("distribution.net"),
      dataIndex: "net_cents",
      render: (value: number) => money(value),
    },
    { title: t("distribution.channel"), dataIndex: "channel" },
    { title: t("distribution.account"), key: "account", render: (_, row) => `${row.account_name} ${row.account_no}` },
    {
      title: t("distribution.status"),
      dataIndex: "status",
      render: (value: string) => <Tag color={statusColor(value)}>{statusLabel(t, "distribution", value)}</Tag>,
    },
    {
      title: t("distribution.actions"),
      key: "actions",
      render: (_, row) =>
        canManage ? (
          <Space size={0} wrap>
            {row.status === "pending" ? (
              <>
                <Button
                  type="link"
                  onClick={() =>
                    decide.mutate({ id: row.id, approve: true })
                  }
                >
                  {t("distribution.approve")}
                </Button>
                <Button
                  type="link"
                  danger
                  onClick={() => decide.mutate({ id: row.id, approve: false })}
                >
                  {t("distribution.reject")}
                </Button>
              </>
            ) : null}
            {row.status === "approved" ? (
              <Button
                type="link"
                onClick={() => {
                  payForm.resetFields();
                  setPaying(row);
                }}
              >
                {t("distribution.markPaid")}
              </Button>
            ) : null}
          </Space>
        ) : null,
    },
  ];

  return (
    <AdminPage>
      <Tabs
        activeKey={tab}
        onChange={setTab}
        items={[
          {
            key: "distributors",
            label: t("distribution.distributors"),
            children: (
              <Card className="fa-card">
                <Input.Search
                  allowClear
                  loading={searching}
                  placeholder={t("distribution.search")}
                  style={{ width: 240, marginBottom: 16 }}
                  onSearch={(value) => void searchDistributors(value)}
                />
                <Table<DistributorAdminView>
                  rowKey={(row) => `${row.distributor.tenant_id}:${row.distributor.member_id}`}
                  loading={distributorsQuery.isLoading}
                  dataSource={distributors}
                  columns={distributorColumns}
                  pagination={{ pageSize: 20, showSizeChanger: false }}
                />
              </Card>
            ),
          },
          {
            key: "levels",
            label: t("distribution.levels"),
            children: (
              <Card className="fa-card">
                <Space style={{ marginBottom: 16 }}>
                  <Button
                    type="primary"
                    disabled={!canManage}
                    onClick={() => openLevelEditor()}
                  >
                    {t("distribution.addLevel")}
                  </Button>
                </Space>
                <Table<DistributionLevel>
                  rowKey="id"
                  loading={levelsQuery.isLoading}
                  dataSource={levels}
                  pagination={false}
                  columns={[
                    { title: t("distribution.levelRank"), dataIndex: "rank" },
                    { title: t("distribution.levelName"), dataIndex: "name" },
                    {
                      title: t("distribution.defaultLevel"),
                      dataIndex: "is_default",
                      render: (value: boolean) => (value ? <Tag color="green">{t("distribution.yes")}</Tag> : "-"),
                    },
                    {
                      title: t("distribution.levelRates"),
                      key: "rates",
                      render: (_, row) =>
                        rule?.commission_mode === "fixed"
                          ? `${row.first_cents ?? "-"} / ${row.second_cents ?? "-"}`
                          : `${row.first_bps ?? "-"} / ${row.second_bps ?? "-"}`,
                    },
                    {
                      title: t("distribution.thresholds"),
                      key: "thresholds",
                      render: (_, row) =>
                        [
                          row.min_commission_cents != null
                            ? `commission≥${row.min_commission_cents}`
                            : null,
                          row.min_team_sales_cents != null
                            ? `team-sales≥${row.min_team_sales_cents}`
                            : null,
                          row.min_direct_invites != null
                            ? `invites≥${row.min_direct_invites}`
                            : null,
                          row.min_team_size != null ? `team≥${row.min_team_size}` : null,
                        ]
                          .filter(Boolean)
                          .join(" · ") || "-",
                    },
                    {
                      title: t("distribution.status"),
                      dataIndex: "enabled",
                      render: (value: boolean) => (
                        <Tag color={value ? "green" : "red"}>
                          {value ? t("distribution.included") : t("distribution.excluded")}
                        </Tag>
                      ),
                    },
                    {
                      title: t("distribution.actions"),
                      key: "actions",
                      render: (_, row) =>
                        canManage ? (
                          <Space size={0}>
                            <Button type="link" onClick={() => openLevelEditor(row)}>
                              {t("distribution.edit")}
                            </Button>
                            <Popconfirm
                              title={t("distribution.deleteLevelConfirm")}
                              onConfirm={() => deleteLevel.mutate(row.id)}
                            >
                              <Button type="link" danger>
                                {t("distribution.delete")}
                              </Button>
                            </Popconfirm>
                          </Space>
                        ) : null,
                    },
                  ]}
                />
              </Card>
            ),
          },
          {
            key: "catalog",
            label: t("distribution.catalog"),
            children: (
              <Card className="fa-card">
                <Space size="middle" wrap style={{ marginBottom: 16 }}>
                  <Input
                    allowClear
                    value={catalogSource}
                    placeholder={t("distribution.sourceModule")}
                    style={{ width: 160 }}
                    onChange={(event) => setCatalogSource(event.target.value)}
                  />
                  <Select
                    allowClear
                    value={catalogKind || undefined}
                    placeholder={t("distribution.subjectKind")}
                    style={{ width: 140 }}
                    options={[
                      { value: "product", label: t("distribution.kindProduct") },
                      { value: "sku", label: t("distribution.kindSku") },
                    ]}
                    onChange={(value) => setCatalogKind(value ?? "")}
                  />
                  <Button
                    type="primary"
                    disabled={!canManage}
                    onClick={() => openCatalogEditor()}
                  >
                    {t("distribution.addCatalog")}
                  </Button>
                </Space>
                <Alert
                  type="info"
                  showIcon
                  style={{ marginBottom: 16 }}
                  title={t("distribution.catalogHint")}
                />
                <Table<DistributionCatalogRule>
                  rowKey={(row) =>
                    `${row.tenant_id}:${row.source_module}:${row.subject_kind}:${row.subject_id}`
                  }
                  loading={catalogQuery.isLoading}
                  dataSource={catalogRules}
                  columns={catalogColumns}
                  pagination={{ pageSize: 20, showSizeChanger: false }}
                />
              </Card>
            ),
          },
          {
            key: "commissions",
            label: t("distribution.commissions"),
            children: (
              <Card className="fa-card">
                <Space size="middle" wrap style={{ marginBottom: 16 }}>
                  <Select
                    allowClear
                    placeholder={t("distribution.status")}
                    style={{ width: 160 }}
                    options={statusOptions(t, "distribution", ["frozen", "available", "cancelled"])}
                    onChange={(value) => setCommissionStatus(value ?? "")}
                  />
                  <Select
                    allowClear
                    placeholder={t("distribution.kind")}
                    style={{ width: 160 }}
                    options={[
                      { value: "order", label: t("distribution.kind_order") },
                      { value: "self", label: t("distribution.kind_self") },
                      { value: "invite", label: t("distribution.kind_invite") },
                      { value: "region", label: t("distribution.kind_region") },
                    ]}
                    onChange={(value) => setCommissionKind(value ?? "")}
                  />
                </Space>
                <Table<CommissionRecord>
                  rowKey="id"
                  loading={commissionsQuery.isLoading}
                  dataSource={commissions}
                  columns={commissionColumns}
                  pagination={{ pageSize: 20, showSizeChanger: false }}
                />
              </Card>
            ),
          },
          {
            key: "withdrawals",
            label: t("distribution.withdrawals"),
            children: (
              <Card className="fa-card">
                <Select
                  allowClear
                  placeholder={t("distribution.status")}
                  style={{ width: 160, marginBottom: 16 }}
                  options={statusOptions(t, "distribution", ["pending", "approved", "rejected", "paid"])}
                  onChange={(value) => setWithdrawalStatus(value ?? "")}
                />
                <Table<Withdrawal>
                  rowKey="id"
                  loading={withdrawalsQuery.isLoading}
                  dataSource={withdrawals}
                  columns={withdrawalColumns}
                  pagination={{ pageSize: 20, showSizeChanger: false }}
                />
              </Card>
            ),
          },
          {
            key: "regions",
            label: t("distribution.regionAgents"),
            children: (
              <Card className="fa-card">
                <Space style={{ marginBottom: 16 }}>
                  <Button
                    type="primary"
                    disabled={!canManage}
                    onClick={() => openRegionEditor()}
                  >
                    {t("distribution.addRegion")}
                  </Button>
                </Space>
                <Table<RegionAgent>
                  rowKey="id"
                  loading={regionAgentsQuery.isLoading}
                  dataSource={regionAgents}
                  pagination={false}
                  columns={[
                    {
                      title: t("distribution.regionLevel"),
                      dataIndex: "region_level",
                      render: (value: string) => t(`distribution.region_${value}`),
                    },
                    { title: t("distribution.regionCode"), dataIndex: "region_code" },
                    {
                      title: t("distribution.member"),
                      dataIndex: "member_id",
                      render: (value: string) => memberLabel(value),
                    },
                    {
                      title: t("distribution.regionRate"),
                      key: "rate",
                      render: (_, row) =>
                        row.mode
                          ? row.mode === "percent"
                            ? `${row.bps ?? "-"} bps`
                            : `${row.cents ?? "-"} ${t("distribution.cents")}`
                          : t("distribution.inherit"),
                    },
                    {
                      title: t("distribution.status"),
                      dataIndex: "enabled",
                      render: (value: boolean) => (
                        <Tag color={value ? "green" : "red"}>
                          {value ? t("distribution.included") : t("distribution.excluded")}
                        </Tag>
                      ),
                    },
                    {
                      title: t("distribution.actions"),
                      key: "actions",
                      render: (_, row) =>
                        canManage ? (
                          <Space size={0}>
                            <Button type="link" onClick={() => openRegionEditor(row)}>
                              {t("distribution.edit")}
                            </Button>
                            <Popconfirm
                              title={t("distribution.deleteRegionConfirm")}
                              onConfirm={() => deleteRegion.mutate(row.id)}
                            >
                              <Button type="link" danger>
                                {t("distribution.delete")}
                              </Button>
                            </Popconfirm>
                          </Space>
                        ) : null,
                    },
                  ]}
                />
              </Card>
            ),
          },
          {
            key: "settings",
            label: t("distribution.settings"),
            children: (
              <Card className="fa-card">
                {ruleQuery.isError ? (
                  <Alert type="error" showIcon title={String(ruleQuery.error)} />
                ) : null}
                <Form<DistributionRuleInput>
                  form={ruleForm}
                  layout="vertical"
                  initialValues={
                    rule ?? {
                      enabled: false,
                      first_bps: 1000,
                      second_bps: 500,
                      max_depth: 3,
                      frozen_days: 7,
                      min_withdraw_cents: 1000,
                      withdraw_fee_bps: 0,
                      commission_mode: "percent",
                      first_cents: 0,
                      second_cents: 0,
                      self_purchase_enabled: false,
                      self_bps: 0,
                      self_cents: 0,
                      invite_reward_cents: 0,
                      region_bps: 0,
                      region_cents: 0,
                    }
                  }
                  onFinish={(values) => saveRule.mutate(values)}
                  key={rule?.updated_at_unix_ms ?? 0}
                >
                  <Form.Item name="enabled" label={t("distribution.enabled")} valuePropName="checked">
                    <Switch />
                  </Form.Item>
                  <Form.Item name="commission_mode" label={t("distribution.mode")}>
                    <Select
                      style={{ width: 180 }}
                      options={[
                        { value: "percent", label: t("distribution.mode_percent") },
                        { value: "fixed", label: t("distribution.mode_fixed") },
                      ]}
                    />
                  </Form.Item>
                  <Space size="middle" wrap>
                    <Form.Item name="first_cents" label={t("distribution.firstCents")}>
                      <InputNumber min={0} style={{ width: 160 }} />
                    </Form.Item>
                    <Form.Item name="second_cents" label={t("distribution.secondCents")}>
                      <InputNumber min={0} style={{ width: 160 }} />
                    </Form.Item>
                    <Form.Item
                      name="invite_reward_cents"
                      label={t("distribution.inviteReward")}
                    >
                      <InputNumber min={0} style={{ width: 160 }} />
                    </Form.Item>
                  </Space>
                  <Form.Item
                    name="self_purchase_enabled"
                    label={t("distribution.selfPurchase")}
                    valuePropName="checked"
                  >
                    <Switch />
                  </Form.Item>
                  <Space size="middle" wrap>
                    <Form.Item name="self_bps" label={t("distribution.selfBps")}>
                      <InputNumber min={0} max={10000} style={{ width: 160 }} />
                    </Form.Item>
                    <Form.Item name="self_cents" label={t("distribution.selfCents")}>
                      <InputNumber min={0} style={{ width: 160 }} />
                    </Form.Item>
                    <Form.Item name="region_bps" label={t("distribution.regionBps")}>
                      <InputNumber min={0} max={10000} style={{ width: 160 }} />
                    </Form.Item>
                    <Form.Item name="region_cents" label={t("distribution.regionCents")}>
                      <InputNumber min={0} style={{ width: 160 }} />
                    </Form.Item>
                  </Space>
                  <Space size="middle" wrap>
                    <Form.Item name="first_bps" label={t("distribution.firstBps")}>
                      <InputNumber min={0} max={10000} style={{ width: 160 }} />
                    </Form.Item>
                    <Form.Item name="second_bps" label={t("distribution.secondBps")}>
                      <InputNumber min={0} max={10000} style={{ width: 160 }} />
                    </Form.Item>
                    <Form.Item name="max_depth" label={t("distribution.maxDepth")}>
                      <InputNumber min={1} max={3} style={{ width: 140 }} />
                    </Form.Item>
                    <Form.Item name="frozen_days" label={t("distribution.frozenDays")}>
                      <InputNumber min={0} max={365} style={{ width: 140 }} />
                    </Form.Item>
                    <Form.Item
                      name="min_withdraw_cents"
                      label={t("distribution.minWithdraw")}
                    >
                      <InputNumber min={0} style={{ width: 160 }} />
                    </Form.Item>
                    <Form.Item name="withdraw_fee_bps" label={t("distribution.feeBps")}>
                      <InputNumber min={0} max={5000} style={{ width: 160 }} />
                    </Form.Item>
                  </Space>
                  <Button type="primary" htmlType="submit" disabled={!canManage}>
                    {t("distribution.save")}
                  </Button>
                </Form>
              </Card>
            ),
          },
        ]}
      />
      <Modal
        open={paying != null}
        title={t("distribution.markPaid")}
        confirmLoading={pay.isPending}
        onCancel={() => setPaying(null)}
        onOk={() =>
          void payForm.validateFields().then((values) => {
            if (!paying) return;
            pay.mutate(
              { id: paying.id, ref: values.external_ref.trim() },
              { onSuccess: () => setPaying(null) },
            );
          })
        }
        forceRender
      >
        <Form form={payForm} layout="vertical">
          <Form.Item
            name="external_ref"
            label={t("distribution.externalRef")}
            rules={[{ required: true }]}
          >
            <Input placeholder="bank-txn-id" />
          </Form.Item>
        </Form>
      </Modal>
      <Modal
        open={catalogEditor !== undefined}
        title={
          catalogEditor
            ? t("distribution.editCatalog")
            : t("distribution.addCatalog")
        }
        confirmLoading={saveCatalog.isPending}
        onCancel={() => setCatalogEditor(undefined)}
        onOk={() =>
          void catalogForm.validateFields().then((values) => {
            saveCatalog.mutate(values);
          })
        }
        forceRender
      >
        <Form form={catalogForm} layout="vertical">
          <Form.Item
            name="source_module"
            label={t("distribution.sourceModule")}
            rules={[{ required: true }]}
          >
            <Input placeholder="mall" disabled={catalogEditor != null} />
          </Form.Item>
          <Form.Item
            name="subject_kind"
            label={t("distribution.subjectKind")}
            rules={[{ required: true }]}
          >
            <Select
              disabled={catalogEditor != null}
              options={[
                { value: "product", label: t("distribution.kindProduct") },
                { value: "sku", label: t("distribution.kindSku") },
              ]}
            />
          </Form.Item>
          <Form.Item
            name="subject_id"
            label={t("distribution.subjectId")}
            rules={[{ required: true }]}
          >
            <Input disabled={catalogEditor != null} />
          </Form.Item>
          <Form.Item name="level_id" label={t("distribution.level")}>
            <Select
              allowClear
              placeholder={t("distribution.allLevels")}
              disabled={catalogEditor != null}
              options={levels.map((row) => ({ value: row.id, label: row.name }))}
            />
          </Form.Item>
          <Form.Item name="mode" label={t("distribution.mode")}>
            <Select
              options={[
                { value: "inherit", label: t("distribution.catalogMode_inherit") },
                { value: "percent", label: t("distribution.catalogMode_percent") },
                { value: "fixed", label: t("distribution.catalogMode_fixed") },
              ]}
            />
          </Form.Item>
          <Space size="middle" wrap>
            <Form.Item name="first_cents" label={t("distribution.firstCents")}>
              <InputNumber min={0} style={{ width: 160 }} />
            </Form.Item>
            <Form.Item name="second_cents" label={t("distribution.secondCents")}>
              <InputNumber min={0} style={{ width: 160 }} />
            </Form.Item>
          </Space>
          <Form.Item
            name="enabled"
            label={t("distribution.catalogEnabled")}
            valuePropName="checked"
          >
            <Switch />
          </Form.Item>
          <Space size="middle" wrap>
            <Form.Item name="first_bps" label={t("distribution.firstBps")}>
              <InputNumber
                min={0}
                max={10000}
                style={{ width: 160 }}
                placeholder={t("distribution.inherit")}
              />
            </Form.Item>
            <Form.Item name="second_bps" label={t("distribution.secondBps")}>
              <InputNumber
                min={0}
                max={10000}
                style={{ width: 160 }}
                placeholder={t("distribution.inherit")}
              />
            </Form.Item>
          </Space>
        </Form>
      </Modal>
      <Modal
        open={levelEditor !== undefined}
        title={levelEditor ? t("distribution.editLevel") : t("distribution.addLevel")}
        confirmLoading={saveLevel.isPending}
        onCancel={() => setLevelEditor(undefined)}
        onOk={() =>
          void levelForm.validateFields().then((values) => {
            saveLevel.mutate({ ...values, id: levelEditor?.id });
          })
        }
        width={DIALOG_WIDTHS.formModal}
        forceRender
      >
        <Form form={levelForm} layout="vertical">
          <Space size="middle" wrap>
            <Form.Item name="name" label={t("distribution.levelName")} rules={[{ required: true }]}>
              <Input style={{ width: 200 }} />
            </Form.Item>
            <Form.Item name="rank" label={t("distribution.levelRank")} rules={[{ required: true }]}>
              <InputNumber min={1} max={10} style={{ width: 120 }} />
            </Form.Item>
            <Form.Item name="enabled" label={t("distribution.enabled")} valuePropName="checked">
              <Switch />
            </Form.Item>
            <Form.Item
              name="is_default"
              label={t("distribution.defaultLevel")}
              valuePropName="checked"
            >
              <Switch />
            </Form.Item>
          </Space>
          <Space size="middle" wrap>
            <Form.Item name="first_bps" label={t("distribution.firstBps")}>
              <InputNumber min={0} max={10000} style={{ width: 150 }} placeholder={t("distribution.inherit")} />
            </Form.Item>
            <Form.Item name="second_bps" label={t("distribution.secondBps")}>
              <InputNumber min={0} max={10000} style={{ width: 150 }} placeholder={t("distribution.inherit")} />
            </Form.Item>
            <Form.Item name="first_cents" label={t("distribution.firstCents")}>
              <InputNumber min={0} style={{ width: 150 }} placeholder={t("distribution.inherit")} />
            </Form.Item>
            <Form.Item name="second_cents" label={t("distribution.secondCents")}>
              <InputNumber min={0} style={{ width: 150 }} placeholder={t("distribution.inherit")} />
            </Form.Item>
          </Space>
          <Space size="middle" wrap>
            <Form.Item name="self_bps" label={t("distribution.selfBps")}>
              <InputNumber min={0} max={10000} style={{ width: 150 }} />
            </Form.Item>
            <Form.Item name="self_cents" label={t("distribution.selfCents")}>
              <InputNumber min={0} style={{ width: 150 }} />
            </Form.Item>
            <Form.Item name="invite_reward_cents" label={t("distribution.inviteReward")}>
              <InputNumber min={0} style={{ width: 150 }} />
            </Form.Item>
          </Space>
          <Space size="middle" wrap>
            <Form.Item name="min_commission_cents" label={t("distribution.minCommission")}>
              <InputNumber min={0} style={{ width: 160 }} />
            </Form.Item>
            <Form.Item name="min_team_sales_cents" label={t("distribution.minTeamSales")}>
              <InputNumber min={0} style={{ width: 160 }} />
            </Form.Item>
            <Form.Item name="min_direct_invites" label={t("distribution.minInvites")}>
              <InputNumber min={0} style={{ width: 140 }} />
            </Form.Item>
            <Form.Item name="min_team_size" label={t("distribution.minTeamSize")}>
              <InputNumber min={0} style={{ width: 140 }} />
            </Form.Item>
          </Space>
        </Form>
      </Modal>
      <Modal
        open={levelTarget != null}
        title={t("distribution.setLevel")}
        confirmLoading={assignLevel.isPending}
        onCancel={() => setLevelTarget(null)}
        onOk={() =>
          void assignForm.validateFields().then((values) => {
            if (!levelTarget) return;
            assignLevel.mutate({
              memberId: levelTarget.distributor.member_id,
              levelId: values.level_id,
            });
          })
        }
        forceRender
      >
        <Form form={assignForm} layout="vertical">
          <Form.Item name="level_id" label={t("distribution.level")}>
            <Select
              allowClear
              placeholder={t("distribution.defaultLevel")}
              options={levels.map((row) => ({ value: row.id, label: row.name }))}
            />
          </Form.Item>
        </Form>
      </Modal>
      <Modal
        open={regionEditor !== undefined}
        title={regionEditor ? t("distribution.editRegion") : t("distribution.addRegion")}
        confirmLoading={saveRegion.isPending}
        onCancel={() => setRegionEditor(undefined)}
        onOk={() =>
          void regionForm.validateFields().then((values) => {
            saveRegion.mutate({ ...values, id: regionEditor?.id });
          })
        }
        forceRender
      >
        <Form form={regionForm} layout="vertical">
          <Space size="middle" wrap>
            <Form.Item
              name="region_level"
              label={t("distribution.regionLevel")}
              rules={[{ required: true }]}
            >
              <Select
                style={{ width: 140 }}
                options={[
                  { value: "province", label: t("distribution.region_province") },
                  { value: "city", label: t("distribution.region_city") },
                  { value: "district", label: t("distribution.region_district") },
                ]}
              />
            </Form.Item>
            <Form.Item
              name="region_code"
              label={t("distribution.regionCode")}
              rules={[{ required: true }]}
            >
              <Input style={{ width: 160 }} placeholder="110000" />
            </Form.Item>
            <Form.Item
              name="member_id"
              label={t("distribution.member")}
              rules={[{ required: true }]}
            >
              <Input style={{ width: 220 }} />
            </Form.Item>
          </Space>
          <Space size="middle" wrap>
            <Form.Item name="enabled" label={t("distribution.enabled")} valuePropName="checked">
              <Switch />
            </Form.Item>
            <Form.Item name="mode" label={t("distribution.mode")}>
              <Select
                allowClear
                placeholder={t("distribution.inherit")}
                style={{ width: 160 }}
                options={[
                  { value: "percent", label: t("distribution.mode_percent") },
                  { value: "fixed", label: t("distribution.mode_fixed") },
                ]}
              />
            </Form.Item>
            <Form.Item name="bps" label={t("distribution.firstBps")}>
              <InputNumber min={0} max={10000} style={{ width: 140 }} />
            </Form.Item>
            <Form.Item name="cents" label={t("distribution.cents")}>
              <InputNumber min={0} style={{ width: 140 }} />
            </Form.Item>
          </Space>
        </Form>
      </Modal>
    </AdminPage>
  );
}
