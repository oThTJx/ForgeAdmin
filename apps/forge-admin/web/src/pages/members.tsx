import { PageContainer } from "@ant-design/pro-components";
import { App, Table, Tag } from "antd";
import { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { adminApi } from "@/admin/shell/admin-api";

type MemberRow = {
  id: string;
  mobile?: string | null;
  nickname?: string;
  status?: string;
};

export function MembersPage() {
  const { t } = useTranslation();
  const { message } = App.useApp();
  const [loading, setLoading] = useState(false);
  const [rows, setRows] = useState<MemberRow[]>([]);
  const [total, setTotal] = useState(0);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      const res = await adminApi.members.list({ start: 0, limit: 50 });
      setRows((res.data ?? []) as MemberRow[]);
      setTotal(res.total ?? 0);
    } catch (e) {
      message.error(e instanceof Error ? e.message : String(e));
    } finally {
      setLoading(false);
    }
  }, [message]);

  useEffect(() => {
    void load();
  }, [load]);

  return (
    <PageContainer title={t("members.title")}>
      <Table
        rowKey="id"
        loading={loading}
        dataSource={rows}
        pagination={{ total, pageSize: 50 }}
        columns={[
          { title: "ID", dataIndex: "id", ellipsis: true },
          { title: t("members.mobile"), dataIndex: "mobile" },
          { title: t("members.nickname"), dataIndex: "nickname" },
          {
            title: t("members.status"),
            dataIndex: "status",
            render: (v: string) => (
              <Tag color={v === "active" ? "green" : "default"}>{v}</Tag>
            ),
          },
        ]}
      />
    </PageContainer>
  );
}
