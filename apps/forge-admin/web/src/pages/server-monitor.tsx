import { ReloadOutlined } from "@ant-design/icons";
import {
  formatBytes,
  formatDateTime,
  formatUptime,
  percentUsed,
  type MonitorSnapshot,
} from "@/admin";
import {
  App,
  Button,
  Card,
  Col,
  Descriptions,
  Progress,
  Row,
  Space,
  Statistic,
  Table,
  Tag,
  Typography,
} from "antd";
import { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { AdminPage } from "../components/AdminPage";
import { AdminState } from "../components/AdminState";
import { adminApi } from "../forge-client";

type DiskRow = MonitorSnapshot["disks"][number];

export function ServerMonitorPage() {
  const { t, i18n } = useTranslation();
  const { message } = App.useApp();
  const [snapshot, setSnapshot] = useState<MonitorSnapshot | null>(null);
  const [dbOk, setDbOk] = useState<boolean | null>(null);
  const [loading, setLoading] = useState(false);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [refreshedAt, setRefreshedAt] = useState<number>(0);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      setSnapshot(await adminApi.monitor());
      setRefreshedAt(Date.now());
      setLoadError(null);
    } catch (error) {
      const text = (error as Error).message || t("server.loadFailed");
      setLoadError(text);
      message.error(text);
    } finally {
      setLoading(false);
    }
    try {
      await adminApi.ready();
      setDbOk(true);
    } catch {
      setDbOk(false);
    }
  }, [message, t]);

  useEffect(() => {
    void load();
    const timer = window.setInterval(() => void load(), 10_000);
    return () => window.clearInterval(timer);
  }, [load]);

  const cpu = snapshot?.cpu.usage_percent ?? 0;
  const memory = snapshot ? percentUsed(snapshot.memory.used, snapshot.memory.total) : 0;
  const locale = i18n.language as "zh-CN" | "en-US";

  return (
    <AdminPage
      title={t("server.title")}
      subtitle={t("server.autoRefresh")}
      extra={
        <Button icon={<ReloadOutlined />} loading={loading} onClick={() => void load()}>
          {t("common.refresh")}
        </Button>
      }
    >
      <Row gutter={[16, 16]}>
        <Col xs={24} md={8}>
          <Card variant="borderless" className="fa-card fa-metric-card">
            <Progress type="circle" percent={cpu} size={96} status={cpu > 85 ? "exception" : "normal"} format={(value) => `${Number(value ?? 0).toFixed(0)}%`} />
            <div>
              <Statistic title={t("server.cpu")} value={cpu} precision={1} suffix="%" />
              <Typography.Text type="secondary">
                {t("server.cores")}: {snapshot?.cpu.cores ?? "-"} · {snapshot?.cpu.brand || "-"}
              </Typography.Text>
            </div>
          </Card>
        </Col>
        <Col xs={24} md={8}>
          <Card variant="borderless" className="fa-card fa-metric-card">
            <Progress type="circle" percent={memory} size={96} status={memory > 85 ? "exception" : "normal"} format={(value) => `${Number(value ?? 0).toFixed(0)}%`} />
            <div>
              <Statistic
                title={t("server.memory")}
                value={snapshot ? formatBytes(snapshot.memory.used) : "-"}
              />
              <Typography.Text type="secondary">
                {snapshot ? `${formatBytes(snapshot.memory.used)} / ${formatBytes(snapshot.memory.total)}` : "-"}
              </Typography.Text>
            </div>
          </Card>
        </Col>
        <Col xs={24} md={8}>
          <Card variant="borderless" className="fa-card fa-metric-card">
            <div className="fa-metric-icon">RSS</div>
            <div>
              <Statistic title={t("server.rss")} value={snapshot ? formatBytes(snapshot.process.rss_bytes) : "-"} />
              <Typography.Text type="secondary">
                {t("server.cpuUsage")}: {snapshot ? `${snapshot.process.cpu_percent.toFixed(1)}%` : "-"} ·{" "}
                {t("server.threads")}: {snapshot?.process.threads ?? "-"}
              </Typography.Text>
            </div>
          </Card>
        </Col>
      </Row>

      <Card
        variant="borderless"
        className="fa-card"
        style={{ marginTop: 16 }}
        title={t("server.host")}
        extra={
          <Space size={12}>
            <Typography.Text type="secondary">
              {t("server.refreshedAt", { time: formatDateTime(refreshedAt, locale) })}
            </Typography.Text>
            {dbOk === null ? null : dbOk ? (
              <Tag color="success">{t("server.dbOk")}</Tag>
            ) : (
              <Tag color="error">{t("server.dbDown")}</Tag>
            )}
          </Space>
        }
      >
        <Descriptions column={{ xs: 1, sm: 2, md: 3 }}>
          <Descriptions.Item label={t("server.hostname")}>{snapshot?.host.name ?? "-"}</Descriptions.Item>
          <Descriptions.Item label={t("server.os")}>{snapshot?.host.os ?? "-"}</Descriptions.Item>
          <Descriptions.Item label={t("server.kernel")}>{snapshot?.host.kernel ?? "-"}</Descriptions.Item>
          <Descriptions.Item label={t("server.arch")}>{snapshot?.host.arch ?? "-"}</Descriptions.Item>
          <Descriptions.Item label={t("server.uptime")}>
            {snapshot ? formatUptime(snapshot.host.uptime_secs) : "-"}
          </Descriptions.Item>
          <Descriptions.Item label={t("server.db")}>
            {dbOk === null ? "-" : dbOk ? t("server.dbOk") : t("server.dbDown")}
          </Descriptions.Item>
        </Descriptions>
      </Card>

      <Card variant="borderless" className="fa-card" style={{ marginTop: 16 }} title={t("server.disks")}>
        <Table<DiskRow>
          rowKey="mount"
          size="small"
          pagination={false}
          dataSource={snapshot?.disks ?? []}
          locale={{
            emptyText: loadError ? (
              <AdminState
                tone="error"
                title={t("common.loadFailed")}
                description={loadError}
                action={<Button onClick={() => void load()}>{t("common.retry")}</Button>}
              />
            ) : (
              <AdminState
                title={t("server.noDisks")}
                description={t("server.noDisksBody")}
              />
            ),
          }}
          columns={[
            { title: t("server.mount"), dataIndex: "mount" },
            { title: t("server.fs"), dataIndex: "file_system" },
            { title: t("server.total"), dataIndex: "total", render: (value: number) => formatBytes(value) },
            { title: t("server.available"), dataIndex: "available", render: (value: number) => formatBytes(value) },
            {
              title: t("server.usage"),
              width: 240,
              render: (_, row) => {
                const used = percentUsed(row.total - row.available, row.total);
                return (
                  <Progress
                    percent={used}
                    size="small"
                    status={used > 85 ? "exception" : "normal"}
                    format={(value) => t("server.percentUsed", { percent: value ?? 0 })}
                  />
                );
              },
            },
          ]}
        />
      </Card>
    </AdminPage>
  );
}
