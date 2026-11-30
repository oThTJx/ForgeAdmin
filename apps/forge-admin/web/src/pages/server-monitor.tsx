import { PageContainer, ProCard } from "@ant-design/pro-components";
import { ReloadOutlined } from "@ant-design/icons";
import { Button, Card, Descriptions, Progress, Space, Table, Tag, message } from "antd";
import { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { api } from "../api";

type Snapshot = {
  host: {
    name?: string | null;
    os?: string | null;
    kernel?: string | null;
    arch: string;
    uptime_secs: number;
  };
  cpu: { cores: number; brand?: string | null; usage_percent: number };
  memory: { total: number; used: number; available: number };
  disks: Array<{
    name: string;
    mount: string;
    file_system: string;
    total: number;
    available: number;
  }>;
  process: { rss_bytes: number; cpu_percent: number; threads: number };
};

function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "0 B";
  const units = ["B", "KB", "MB", "GB", "TB"];
  const i = Math.min(units.length - 1, Math.floor(Math.log(bytes) / Math.log(1024)));
  return `${(bytes / 1024 ** i).toFixed(i === 0 ? 0 : 1)} ${units[i]}`;
}

function formatUptime(secs: number): string {
  const d = Math.floor(secs / 86400);
  const h = Math.floor((secs % 86400) / 3600);
  const m = Math.floor((secs % 3600) / 60);
  return d > 0 ? `${d}d ${h}h ${m}m` : `${h}h ${m}m`;
}

function percent(used: number, total: number): number {
  return total > 0 ? Math.min(100, Math.round((used / total) * 1000) / 10) : 0;
}

export function ServerMonitorPage() {
  const { t } = useTranslation();
  const [snap, setSnap] = useState<Snapshot | null>(null);
  const [dbOk, setDbOk] = useState<boolean | null>(null);
  const [loading, setLoading] = useState(false);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      setSnap(await api<Snapshot>("/admin/system/monitor"));
    } catch (e) {
      message.error((e as Error).message);
    } finally {
      setLoading(false);
    }
    try {
      await api("/ready");
      setDbOk(true);
    } catch {
      setDbOk(false);
    }
  }, []);

  useEffect(() => {
    void load();
    const timer = window.setInterval(() => void load(), 10_000);
    return () => window.clearInterval(timer);
  }, [load]);

  const memPercent = snap ? percent(snap.memory.used, snap.memory.total) : 0;

  return (
    <PageContainer
      header={{
        title: t("server.title"),
        subTitle: t("server.subtitle"),
        extra: [
          <Button
            key="refresh"
            icon={<ReloadOutlined />}
            loading={loading}
            onClick={() => void load()}
          >
            {t("common.refresh")}
          </Button>,
        ],
      }}
    >
      <Space direction="vertical" size={16} style={{ width: "100%" }}>
        <ProCard title={t("server.host")} bordered>
          <Descriptions column={{ xs: 1, sm: 2, md: 3 }}>
            <Descriptions.Item label={t("server.hostname")}>{snap?.host.name ?? "-"}</Descriptions.Item>
            <Descriptions.Item label={t("server.os")}>{snap?.host.os ?? "-"}</Descriptions.Item>
            <Descriptions.Item label={t("server.kernel")}>{snap?.host.kernel ?? "-"}</Descriptions.Item>
            <Descriptions.Item label={t("server.arch")}>{snap?.host.arch ?? "-"}</Descriptions.Item>
            <Descriptions.Item label={t("server.uptime")}>
              {snap ? formatUptime(snap.host.uptime_secs) : "-"}
            </Descriptions.Item>
            <Descriptions.Item label={t("server.db")}>
              {dbOk === null ? "-" : dbOk ? <Tag color="green">{t("server.dbOk")}</Tag> : <Tag color="red">{t("server.dbDown")}</Tag>}
            </Descriptions.Item>
          </Descriptions>
        </ProCard>

        <ProCard gutter={16} split="vertical" bordered>
          <ProCard title={t("server.cpu")}>
            <Progress percent={snap?.cpu.usage_percent ?? 0} status="active" />
            <div style={{ marginTop: 8, color: "rgba(0,0,0,0.45)" }}>
              {t("server.cores")}: {snap?.cpu.cores ?? "-"} · {snap?.cpu.brand || "-"}
            </div>
          </ProCard>
          <ProCard title={t("server.memory")}>
            <Progress percent={memPercent} status={memPercent > 85 ? "exception" : "active"} />
            <div style={{ marginTop: 8, color: "rgba(0,0,0,0.45)" }}>
              {snap ? `${formatBytes(snap.memory.used)} / ${formatBytes(snap.memory.total)}` : "-"}
            </div>
          </ProCard>
          <ProCard title={t("server.process")}>
            <Descriptions column={1} size="small">
              <Descriptions.Item label={t("server.rss")}>
                {snap ? formatBytes(snap.process.rss_bytes) : "-"}
              </Descriptions.Item>
              <Descriptions.Item label={t("server.cpuUsage")}>
                {snap ? `${snap.process.cpu_percent.toFixed(1)}%` : "-"}
              </Descriptions.Item>
              <Descriptions.Item label={t("server.threads")}>
                {snap?.process.threads ?? "-"}
              </Descriptions.Item>
            </Descriptions>
          </ProCard>
        </ProCard>

        <Card title={t("server.disks")} size="small">
          <Table
            rowKey="mount"
            size="small"
            pagination={false}
            dataSource={snap?.disks ?? []}
            locale={{ emptyText: t("server.noDisks") }}
          >
            <Table.Column dataIndex="mount" title={t("server.mount")} />
            <Table.Column dataIndex="file_system" title={t("server.fs")} />
            <Table.Column dataIndex="total" title={t("server.total")} render={(v: number) => formatBytes(v)} />
            <Table.Column
              dataIndex="available"
              title={t("server.available")}
              render={(v: number) => formatBytes(v)}
            />
            <Table.Column
              title={t("server.usage")}
              render={(_, row: Snapshot["disks"][number]) => (
                <Progress
                  percent={percent(row.total - row.available, row.total)}
                  size="small"
                  style={{ width: 140, marginBottom: 0 }}
                />
              )}
            />
          </Table>
        </Card>
      </Space>
    </PageContainer>
  );
}
