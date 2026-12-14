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
import { formatDateTime } from "@/core/platform/format";
import { statusLabel, statusOptions } from "@/core/platform/status";
import { adminQueryKeys } from "@/core/query/keys";
import { adminApi, distributionApi } from "@/runtime/forge-client";
import type {
  CommissionRecord,
  DistributorAdminView,
  DistributionRuleInput,
  Withdrawal,
} from "@/core/http/distribution-api";
import { useMemberLabels, type MemberRow } from "@/core/crud/use-member-labels";
import { AdminPage } from "@/ui/AdminPage";

function can(permissions: readonly string[], code: string): boolean {
  return permissions.includes("*") || permissions.includes(code);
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
  const [ruleForm] = Form.useForm<DistributionRuleInput>();
  const [paying, setPaying] = useState<Withdrawal | null>(null);
  const [payForm] = Form.useForm<{ external_ref: string }>();

  const ruleQuery = useQuery({
    queryKey: adminQueryKeys.distribution.rule(),
    queryFn: distributionApi.rule,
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
  const commissionsQuery = useQuery({
    queryKey: adminQueryKeys.distribution.commissions({ status: commissionStatus }),
    queryFn: () =>
      distributionApi.commissions({
        status: commissionStatus || undefined,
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
  const distributors = distributorsQuery.data?.data ?? [];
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
      title: t("distribution.joined"),
      dataIndex: ["distributor", "joined_at_unix_ms"],
      render: (value: number) => formatDateTime(value),
    },
  ];

  const commissionColumns: ColumnsType<CommissionRecord> = [
    { title: t("distribution.receiver"), dataIndex: "receiver_id", render: (v) => memberLabel(v) },
    { title: t("distribution.buyer"), dataIndex: "buyer_id", render: (v) => memberLabel(v) },
    { title: t("distribution.source"), key: "source", render: (_, row) => `${row.source_module}:${row.source_id}` },
    { title: t("distribution.tier"), dataIndex: "tier" },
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
            key: "commissions",
            label: t("distribution.commissions"),
            children: (
              <Card className="fa-card">
                <Select
                  allowClear
                  placeholder={t("distribution.status")}
                  style={{ width: 160, marginBottom: 16 }}
                  options={statusOptions(t, "distribution", ["frozen", "available", "cancelled"])}
                  onChange={(value) => setCommissionStatus(value ?? "")}
                />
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
                    }
                  }
                  onFinish={(values) => saveRule.mutate(values)}
                  key={rule?.updated_at_unix_ms ?? 0}
                >
                  <Form.Item name="enabled" label={t("distribution.enabled")} valuePropName="checked">
                    <Switch />
                  </Form.Item>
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
    </AdminPage>
  );
}
