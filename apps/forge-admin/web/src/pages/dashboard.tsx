import {
  ApartmentOutlined,
  AuditOutlined,
  CloudServerOutlined,
  DatabaseOutlined,
  LoginOutlined,
  MenuOutlined,
  ReloadOutlined,
  SafetyOutlined,
  TeamOutlined,
  UserOutlined,
} from "@ant-design/icons";
import {
  formatBytes,
  formatDateTime,
  formatUptime,
  percentUsed,
  type DashboardStats,
  type MonitorSnapshot,
} from "@/admin";
import { useGetIdentity } from "@refinedev/core";
import {
  App,
  Button,
  Card,
  Col,
  Progress,
  Row,
  Space,
  Statistic,
  Tag,
  Typography,
  theme,
} from "antd";
import { useCallback, useEffect, useMemo, useState, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { useNavigate } from "react-router";
import {
  Area,
  AreaChart,
  CartesianGrid,
  Cell,
  Pie,
  PieChart,
  ResponsiveContainer,
  Tooltip as ChartTooltip,
  XAxis,
  YAxis,
} from "recharts";
import { adminApi, authApi } from "../forge-client";
import { dashboardViewData } from "./dashboard-view";

const PIE_COLORS = ["#1677ff", "#36cfc9", "#9254de", "#faad14", "#ff7a45", "#73d13d"];

export function DashboardPage() {
  const { t, i18n } = useTranslation();
  const { message } = App.useApp();
  const navigate = useNavigate();
  const { token } = theme.useToken();
  const { data: identity } = useGetIdentity<{ name?: string; id?: string }>();
  const [stats, setStats] = useState<DashboardStats | null>(null);
  const [monitor, setMonitor] = useState<MonitorSnapshot | null>(null);
  const [dbOk, setDbOk] = useState<boolean | null>(null);
  const [loading, setLoading] = useState(false);
  const locale = i18n.language as "zh-CN" | "en-US";

  const load = useCallback(async () => {
    setLoading(true);
    const [dashboard, snapshot, ready] = await Promise.allSettled([
      adminApi.dashboard(),
      adminApi.monitor(),
      adminApi.ready(),
    ]);
    if (dashboard.status === "fulfilled") setStats(dashboard.value.data);
    else message.error((dashboard.reason as Error).message || t("dashboard.loadFailed"));
    setMonitor(snapshot.status === "fulfilled" ? snapshot.value : null);
    setDbOk(ready.status === "fulfilled");
    setLoading(false);
  }, [message, t]);

  useEffect(() => {
    void load();
    void authApi.me().catch(() => undefined);
  }, [load, identity?.id]);

  const view = useMemo(
    () =>
      stats
        ? dashboardViewData(stats)
        : {
            stats: null,
            roleData: [],
            trend: [],
            recent: [],
          },
    [stats],
  );
  const { roleData, trend, recent } = view;

  const cards: Array<{ key: string; labelKey: string; tipKey: string; icon: ReactNode; to: string }> = [
    { key: "users", labelKey: "dashboard.users", tipKey: "dashboard.usersTip", icon: <UserOutlined />, to: "/system/users" },
    { key: "roles", labelKey: "dashboard.roles", tipKey: "dashboard.rolesTip", icon: <TeamOutlined />, to: "/system/roles" },
    { key: "menus", labelKey: "dashboard.menus", tipKey: "dashboard.menusTip", icon: <MenuOutlined />, to: "/system/menus" },
    { key: "sessions", labelKey: "dashboard.sessions", tipKey: "dashboard.sessionsTip", icon: <CloudServerOutlined />, to: "/monitor/sessions" },
    { key: "login_today", labelKey: "dashboard.loginToday", tipKey: "dashboard.loginTodayTip", icon: <LoginOutlined />, to: "/monitor/login-logs" },
    { key: "login_logs", labelKey: "dashboard.loginLogs", tipKey: "dashboard.loginLogsTip", icon: <AuditOutlined />, to: "/monitor/login-logs" },
  ];

  const cpu = monitor?.cpu.usage_percent ?? 0;
  const memory = monitor ? percentUsed(monitor.memory.used, monitor.memory.total) : 0;
  const today = new Intl.DateTimeFormat(locale, { dateStyle: "full" }).format(new Date());
  const greeting = identity?.name ? t("dashboard.welcome", { name: identity.name }) : t("dashboard.welcomeBack");

  return (
    <div className="fa-dashboard">
      <section className="fa-hero">
        <div className="fa-hero-glow" />
        <div className="fa-hero-body">
          <div className="fa-hero-date">{today}</div>
          <h1>{greeting}</h1>
          <p>{t("dashboard.subtitle")}</p>
          <Space size={8} wrap className="fa-hero-tags">
            <Tag color={dbOk === false ? "error" : "success"} icon={<DatabaseOutlined />}>
              {t("server.db")}: {dbOk === null ? "-" : dbOk ? t("dashboard.healthy") : t("dashboard.attention")}
            </Tag>
            <Tag color="processing" icon={<CloudServerOutlined />}>
              {t("dashboard.sessions")}: {stats?.sessions ?? 0}
            </Tag>
            <Tag color="gold" icon={<SafetyOutlined />}>
              {t("dashboard.loginToday")}: {stats?.login_today ?? 0}
            </Tag>
          </Space>
        </div>
        <div className="fa-hero-actions">
          <Button type="primary" ghost icon={<UserOutlined />} onClick={() => navigate("/system/users")}>
            {t("dashboard.manageUsers")}
          </Button>
          <Button ghost icon={<AuditOutlined />} onClick={() => navigate("/monitor/audit")}>
            {t("dashboard.viewAudit")}
          </Button>
          <Button ghost icon={<ApartmentOutlined />} onClick={() => navigate("/system/depts")}>
            {t("depts.title")}
          </Button>
          <Button ghost icon={<ReloadOutlined />} loading={loading} onClick={() => void load()}>
            {t("common.refresh")}
          </Button>
        </div>
      </section>

      <Row gutter={[16, 16]} className="fa-stat-row">
        {cards.map((card) => (
          <Col xs={12} sm={12} md={8} xl={4} key={card.key}>
            <Card hoverable variant="borderless" className="fa-stat-card" onClick={() => navigate(card.to)}>
              <div className="fa-stat-icon">{card.icon}</div>
              <Statistic
                title={t(card.labelKey)}
                value={stats ? stats[card.key as keyof DashboardStats] as number : 0}
              />
              <Typography.Text type="secondary" className="fa-stat-tip">
                {t(card.tipKey)}
              </Typography.Text>
            </Card>
          </Col>
        ))}
      </Row>

      <Row gutter={[16, 16]}>
        <Col xs={24} xl={16}>
          <Card variant="borderless" className="fa-card" title={t("dashboard.loginTrend")}>
            {trend.some((day) => day.success || day.failed) ? (
              <ResponsiveContainer width="100%" height={280}>
                <AreaChart data={trend} margin={{ top: 8, right: 16, left: -16, bottom: 0 }}>
                  <defs>
                    <linearGradient id="fa-success" x1="0" y1="0" x2="0" y2="1">
                      <stop offset="5%" stopColor={token.colorPrimary} stopOpacity={0.45} />
                      <stop offset="95%" stopColor={token.colorPrimary} stopOpacity={0.02} />
                    </linearGradient>
                    <linearGradient id="fa-failed" x1="0" y1="0" x2="0" y2="1">
                      <stop offset="5%" stopColor={token.colorError} stopOpacity={0.35} />
                      <stop offset="95%" stopColor={token.colorError} stopOpacity={0.02} />
                    </linearGradient>
                  </defs>
                  <CartesianGrid strokeDasharray="3 3" stroke={token.colorSplit} />
                  <XAxis dataKey="label" tick={{ fontSize: 12 }} stroke={token.colorTextTertiary} />
                  <YAxis allowDecimals={false} tick={{ fontSize: 12 }} stroke={token.colorTextTertiary} />
                  <ChartTooltip
                    contentStyle={{
                      background: token.colorBgElevated,
                      border: `1px solid ${token.colorSplit}`,
                      borderRadius: 10,
                    }}
                  />
                  <Area
                    type="monotone"
                    dataKey="success"
                    name={t("loginLogs.success")}
                    stroke={token.colorPrimary}
                    fill="url(#fa-success)"
                    strokeWidth={2}
                  />
                  <Area
                    type="monotone"
                    dataKey="failed"
                    name={t("loginLogs.failed")}
                    stroke={token.colorError}
                    fill="url(#fa-failed)"
                    strokeWidth={2}
                  />
                </AreaChart>
              </ResponsiveContainer>
            ) : (
              <div className="fa-empty">{t("dashboard.noTrend")}</div>
            )}
          </Card>
        </Col>
        <Col xs={24} xl={8}>
          <Card variant="borderless" className="fa-card" title={t("dashboard.userDistribution")}>
            {roleData.length ? (
              <ResponsiveContainer width="100%" height={280}>
                <PieChart>
                  <Pie data={roleData} dataKey="value" nameKey="name" innerRadius={58} outerRadius={92} paddingAngle={3}>
                    {roleData.map((entry, index) => (
                      <Cell key={entry.name} fill={PIE_COLORS[index % PIE_COLORS.length]} />
                    ))}
                  </Pie>
                  <ChartTooltip
                    contentStyle={{
                      background: token.colorBgElevated,
                      border: `1px solid ${token.colorSplit}`,
                      borderRadius: 10,
                    }}
                  />
                </PieChart>
              </ResponsiveContainer>
            ) : (
              <div className="fa-empty">{t("dashboard.noPermission")}</div>
            )}
            <div className="fa-legend">
              {roleData.slice(0, 6).map((entry, index) => (
                <span key={entry.name}>
                  <i style={{ background: PIE_COLORS[index % PIE_COLORS.length] }} />
                  {entry.name} · {entry.value}
                </span>
              ))}
            </div>
          </Card>
        </Col>
      </Row>

      <Row gutter={[16, 16]} style={{ marginTop: 16 }}>
        <Col xs={24} xl={16}>
          <Card variant="borderless" className="fa-card" title={t("dashboard.recentLogins")}>
            <div className="fa-recent-list">
              {recent.length ? (
                recent.map((log) => (
                  <div key={log.id} className="fa-recent-item">
                    <div className="fa-recent-main">
                      <span className="fa-recent-user">{log.username}</span>
                      <span className="fa-muted">{log.entry ?? "admin"}</span>
                    </div>
                    <div className="fa-recent-side">
                      {log.success ? (
                        <Tag color="success">{t("loginLogs.success")}</Tag>
                      ) : (
                        <Tag color="error">{t("loginLogs.failed")}</Tag>
                      )}
                      <span className="fa-muted">{formatDateTime(log.at_unix, locale)}</span>
                    </div>
                  </div>
                ))
              ) : (
                <div className="fa-empty">{t("dashboard.noPermission")}</div>
              )}
            </div>
          </Card>
        </Col>
        <Col xs={24} xl={8}>
          <Card variant="borderless" className="fa-card" title={t("dashboard.systemStatus")}>
            <Space direction="vertical" size={16} style={{ width: "100%" }}>
              <div>
                <div className="fa-status-head">
                  <span>{t("server.cpu")}</span>
                  <span>{cpu.toFixed(1)}%</span>
                </div>
                <Progress percent={cpu} showInfo={false} strokeColor={token.colorPrimary} />
              </div>
              <div>
                <div className="fa-status-head">
                  <span>{t("server.memory")}</span>
                  <span>{memory}%</span>
                </div>
                <Progress percent={memory} showInfo={false} strokeColor={token.colorSuccess} />
              </div>
              <Typography.Text type="secondary">
                {monitor
                  ? `${formatBytes(monitor.memory.used)} / ${formatBytes(monitor.memory.total)} · ${t("server.uptime")} ${formatUptime(monitor.host.uptime_secs)}`
                  : t("dashboard.noPermission")}
              </Typography.Text>
            </Space>
          </Card>
        </Col>
      </Row>

      <Card variant="borderless" className="fa-card fa-module-card" style={{ marginTop: 16 }}>
        <Space size={12} wrap>
          <Tag color="blue">{t("dashboard.productDesc")}</Tag>
          <Typography.Text>{t("dashboard.moduleTitle")}</Typography.Text>
          <Typography.Text type="secondary">{t("dashboard.moduleValue")}</Typography.Text>
        </Space>
      </Card>
    </div>
  );
}
