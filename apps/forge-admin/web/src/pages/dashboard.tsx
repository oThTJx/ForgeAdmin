import {
  ApartmentOutlined,
  ArrowRightOutlined,
  AuditOutlined,
  CloudServerOutlined,
  DatabaseOutlined,
  LoginOutlined,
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
import { App, Button, Skeleton, theme } from "antd";
import { useCallback, useEffect, useMemo, useState, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { useNavigate } from "react-router";
import {
  CartesianGrid,
  Line,
  LineChart,
  ResponsiveContainer,
  Tooltip as ChartTooltip,
  XAxis,
  YAxis,
} from "recharts";
import { adminApi, authApi } from "../forge-client";
import { dashboardViewData } from "./dashboard-view";

type MetricCard = {
  key: keyof Pick<DashboardStats, "users" | "roles" | "sessions" | "login_today">;
  labelKey: string;
  tipKey: string;
  icon: ReactNode;
  to: string;
};

function clampPercent(value: number): number {
  return Math.max(0, Math.min(100, value));
}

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
  const [lastLoadedAt, setLastLoadedAt] = useState<number | null>(null);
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
    setLastLoadedAt(Date.now());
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
  const totals = useMemo(
    () =>
      trend.reduce(
        (sum, point) => ({
          success: sum.success + point.success,
          failed: sum.failed + point.failed,
        }),
        { success: 0, failed: 0 },
      ),
    [trend],
  );
  const totalLogins = totals.success + totals.failed;
  const successRate = totalLogins ? Math.round((totals.success / totalLogins) * 100) : 0;

  const cards: MetricCard[] = [
    {
      key: "users",
      labelKey: "dashboard.users",
      tipKey: "dashboard.usersTip",
      icon: <UserOutlined />,
      to: "/system/users",
    },
    {
      key: "roles",
      labelKey: "dashboard.roles",
      tipKey: "dashboard.rolesTip",
      icon: <TeamOutlined />,
      to: "/system/roles",
    },
    {
      key: "sessions",
      labelKey: "dashboard.sessions",
      tipKey: "dashboard.sessionsTip",
      icon: <CloudServerOutlined />,
      to: "/monitor/sessions",
    },
    {
      key: "login_today",
      labelKey: "dashboard.loginToday",
      tipKey: "dashboard.loginTodayTip",
      icon: <LoginOutlined />,
      to: "/monitor/login-logs",
    },
  ];

  const cpu = clampPercent(monitor?.cpu.usage_percent ?? 0);
  const memory = clampPercent(
    monitor ? percentUsed(monitor.memory.used, monitor.memory.total) : 0,
  );
  const today = new Intl.DateTimeFormat(locale, {
    weekday: "long",
    month: "long",
    day: "numeric",
    year: "numeric",
  }).format(new Date());
  const greeting = identity?.name
    ? t("dashboard.welcome", { name: identity.name })
    : t("dashboard.welcomeBack");
  const systemLabel =
    dbOk === false
      ? t("dashboard.attentionState")
      : dbOk === null
        ? t("dashboard.statusUnknown")
        : t("dashboard.allSystems");
  const rolePeak = Math.max(1, ...roleData.map((entry) => entry.value));

  const trendSummary = t("dashboard.trendSummary", {
    total: totalLogins,
    success: totals.success,
    failed: totals.failed,
    rate: successRate,
  });

  return (
    <div className="fa-dashboard" aria-busy={loading}>
      <header className="fa-dashboard-head">
        <div className="fa-dashboard-heading">
          <h1>{greeting}</h1>
          <p>{t("dashboard.subtitle", { date: today })}</p>
        </div>
        <div className="fa-dashboard-head-actions">
          {lastLoadedAt ? (
            <span className="fa-last-sync">
              {t("dashboard.updatedAt", { time: formatDateTime(lastLoadedAt, locale) })}
            </span>
          ) : null}
          <Button
            className="fa-refresh-button"
            icon={<ReloadOutlined />}
            loading={loading}
            onClick={() => void load()}
          >
            {t("common.refresh")}
          </Button>
        </div>
      </header>

      <section className="fa-command-strip" aria-label={t("dashboard.control")}>
        <div className={`fa-system-signal${dbOk === false ? " is-warning" : ""}`}>
          <span className="fa-signal-dot" aria-hidden />
          <strong>{systemLabel}</strong>
          <span className="fa-signal-divider" aria-hidden />
          <span>{t("dashboard.control")}</span>
        </div>
        <nav className="fa-command-links" aria-label={t("dashboard.quickActions")}>
          <button type="button" onClick={() => navigate("/system/users")}>
            <UserOutlined aria-hidden /> {t("dashboard.manageUsers")}
          </button>
          <button type="button" onClick={() => navigate("/monitor/audit")}>
            <AuditOutlined aria-hidden /> {t("dashboard.viewAudit")}
          </button>
          <button type="button" onClick={() => navigate("/system/depts")}>
            <ApartmentOutlined aria-hidden /> {t("depts.title")}
          </button>
        </nav>
      </section>

      <section className="fa-metric-strip" aria-label={t("dashboard.overview")}>
        {cards.map((card, index) => {
          const value = stats ? stats[card.key] : null;
          return (
            <button
              key={card.key}
              type="button"
              className={`fa-metric-tile${index === 3 ? " is-accent" : ""}`}
              onClick={() => navigate(card.to)}
              aria-label={`${t(card.labelKey)}: ${value ?? t("common.loading")}`}
            >
              <span className="fa-metric-tile-icon" aria-hidden>
                {card.icon}
              </span>
              <span className="fa-metric-copy">
                <span className="fa-metric-label">{t(card.labelKey)}</span>
                {value === null ? (
                  <Skeleton.Input active size="small" style={{ width: 44, minWidth: 44 }} />
                ) : (
                  <strong className="fa-metric-value">{value}</strong>
                )}
                <span className="fa-metric-tip">{t(card.tipKey)}</span>
              </span>
              <ArrowRightOutlined className="fa-metric-arrow" aria-hidden />
            </button>
          );
        })}
      </section>

      <div className="fa-dashboard-grid">
        <section className="fa-dashboard-panel fa-activity-panel">
          <header className="fa-panel-head">
            <div>
              <h2>{t("dashboard.loginActivity")}</h2>
              <p>{t("dashboard.activitySubtitle")}</p>
            </div>
            <button
              type="button"
              className="fa-panel-link"
              onClick={() => navigate("/monitor/login-logs")}
            >
              {t("dashboard.viewAudit")}
              <ArrowRightOutlined aria-hidden />
            </button>
          </header>

          <div className="fa-chart-wrap" role="img" aria-label={t("dashboard.loginTrend")}>
            <p className="fa-sr-only">{trendSummary}</p>
            {trend.some((day) => day.success || day.failed) ? (
              <ResponsiveContainer width="100%" height={220}>
                <LineChart
                  data={trend}
                  margin={{ top: 12, right: 12, left: -18, bottom: 0 }}
                  style={{ cursor: "pointer" }}
                  onClick={() => navigate("/monitor/login-logs")}
                >
                  <CartesianGrid
                    vertical={false}
                    stroke={token.colorBorderSecondary}
                    strokeDasharray="2 7"
                  />
                  <XAxis
                    dataKey="label"
                    axisLine={false}
                    tickLine={false}
                    tick={{ fontSize: 12, fill: token.colorTextTertiary }}
                    tickMargin={12}
                  />
                  <YAxis
                    allowDecimals={false}
                    axisLine={false}
                    tickLine={false}
                    tick={{ fontSize: 11, fill: token.colorTextTertiary }}
                    width={34}
                  />
                  <ChartTooltip
                    cursor={{ stroke: token.colorBorder, strokeDasharray: "3 4" }}
                    contentStyle={{
                      background: token.colorBgElevated,
                      border: `1px solid ${token.colorBorderSecondary}`,
                      borderRadius: 6,
                      boxShadow: "0 12px 30px rgb(42 33 23 / 10%)",
                    }}
                  />
                  <Line
                    type="linear"
                    dataKey="success"
                    name={t("loginLogs.success")}
                    stroke={token.colorPrimary}
                    strokeWidth={2.25}
                    dot={false}
                    activeDot={{ r: 4, strokeWidth: 2, fill: token.colorBgContainer }}
                  />
                  <Line
                    type="linear"
                    dataKey="failed"
                    name={t("loginLogs.failed")}
                    stroke={token.colorText}
                    strokeWidth={1.6}
                    dot={false}
                    activeDot={{ r: 4, strokeWidth: 2, fill: token.colorBgContainer }}
                  />
                </LineChart>
              </ResponsiveContainer>
            ) : (
              <div className="fa-empty">{t("dashboard.noTrend")}</div>
            )}
          </div>

          <footer className="fa-chart-foot">
            <span>
              <i className="is-success" aria-hidden />
              {t("loginLogs.success")} <strong>{totals.success}</strong>
            </span>
            <span>
              <i className="is-failed" aria-hidden />
              {t("loginLogs.failed")} <strong>{totals.failed}</strong>
            </span>
            <span className="fa-success-rate">
              {t("dashboard.successRate")} <strong>{successRate}%</strong>
            </span>
          </footer>
        </section>

        <section className="fa-dashboard-panel fa-system-panel">
          <header className="fa-panel-head">
            <div>
              <h2>{t("dashboard.systemStatus")}</h2>
            </div>
            <span className={`fa-status-chip${dbOk === false ? " is-warning" : ""}`}>
              <i aria-hidden />
              {dbOk === false ? t("dashboard.attention") : t("dashboard.healthy")}
            </span>
          </header>

          <div className="fa-runtime-block">
            <span>{t("server.cpu")}</span>
            <strong>{cpu.toFixed(1)}%</strong>
            <div
              className="fa-meter-track"
              role="progressbar"
              aria-label={t("server.cpu")}
              aria-valuenow={Math.round(cpu)}
              aria-valuemin={0}
              aria-valuemax={100}
            >
              <i style={{ width: `${cpu}%` }} />
            </div>
          </div>
          <div className="fa-runtime-block">
            <span>{t("server.memory")}</span>
            <strong>{memory}%</strong>
            <div
              className="fa-meter-track is-secondary"
              role="progressbar"
              aria-label={t("server.memory")}
              aria-valuenow={memory}
              aria-valuemin={0}
              aria-valuemax={100}
            >
              <i style={{ width: `${memory}%` }} />
            </div>
          </div>

          <dl className="fa-runtime-facts">
            <div>
              <dt>
                <DatabaseOutlined aria-hidden /> {t("server.db")}
              </dt>
              <dd>{dbOk === false ? t("server.dbDown") : dbOk ? t("server.dbOk") : "-"}</dd>
            </div>
            <div>
              <dt>
                <CloudServerOutlined aria-hidden /> {t("server.uptime")}
              </dt>
              <dd>{monitor ? formatUptime(monitor.host.uptime_secs) : "-"}</dd>
            </div>
            <div>
              <dt>
                <SafetyOutlined aria-hidden /> {t("server.memory")}
              </dt>
              <dd>
                {monitor
                  ? `${formatBytes(monitor.memory.used)} / ${formatBytes(monitor.memory.total)}`
                  : "-"}
              </dd>
            </div>
          </dl>
        </section>

        <section className="fa-dashboard-panel fa-recent-logins">
          <header className="fa-panel-head">
            <div>
              <h2>{t("dashboard.recentLogins")}</h2>
            </div>
            <button
              type="button"
              className="fa-panel-link"
              onClick={() => navigate("/monitor/login-logs")}
            >
              {t("common.more")}
              <ArrowRightOutlined aria-hidden />
            </button>
          </header>

          <div className="fa-recent-login-feed">
            {recent.length ? (
              recent.map((log) => (
                <div key={log.id} className="fa-recent-login-row">
                  <div className="fa-recent-login-person">
                    <span className="fa-recent-login-avatar" aria-hidden>
                      {log.username.slice(0, 1).toUpperCase()}
                    </span>
                    <span>
                      <strong>{log.username}</strong>
                      <small>{log.entry ?? "admin"}</small>
                    </span>
                  </div>
                  <span
                    className={`fa-recent-login-status${log.success ? "" : " is-failed"}`}
                  >
                    <i aria-hidden />
                    {log.success ? t("loginLogs.success") : t("loginLogs.failed")}
                  </span>
                  <time dateTime={new Date((log.at_unix ?? 0) * 1000).toISOString()}>
                    {formatDateTime(log.at_unix, locale)}
                  </time>
                </div>
              ))
            ) : (
              <div className="fa-empty">{t("dashboard.noPermission")}</div>
            )}
          </div>
        </section>

        <section className="fa-dashboard-panel fa-role-panel">
          <header className="fa-panel-head">
            <div>
              <h2>{t("dashboard.userDistribution")}</h2>
            </div>
            <strong className="fa-role-count">{roleData.length}</strong>
          </header>
          <div className="fa-role-list">
            {roleData.length ? (
              roleData.slice(0, 6).map((entry) => (
                <button
                  type="button"
                  key={entry.id}
                  className="fa-role-row"
                  onClick={() => navigate("/system/roles")}
                >
                  <span className="fa-role-name">{entry.name}</span>
                  <span>{entry.value}</span>
                  <i aria-hidden style={{ width: `${(entry.value / rolePeak) * 100}%` }} />
                </button>
              ))
            ) : (
              <div className="fa-empty">{t("dashboard.noPermission")}</div>
            )}
          </div>
          <footer className="fa-role-foot">
            <span>{t("dashboard.roleHint")}</span>
            <button type="button" onClick={() => navigate("/system/roles")}>
              {t("dashboard.manageRoles")}
              <ArrowRightOutlined aria-hidden />
            </button>
          </footer>
        </section>
      </div>

    </div>
  );
}
