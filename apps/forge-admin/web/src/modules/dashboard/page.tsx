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
import { useIdentity } from "@/core/auth/identity";
import { formatBytes, formatDateTime, formatUptime, percentUsed } from "@/core/platform/format";
import { type DashboardStats, type MonitorSnapshot } from "@/core/platform/types";
import { adminQueryKeys } from "@/core/query/keys";
import { queryPolicy } from "@/core/query/policies";
import { useQuery } from "@tanstack/react-query";
import { Button, Skeleton } from "antd";
import {
  lazy,
  Suspense,
  useCallback,
  useMemo,
  type ReactNode,
} from "react";
import { useTranslation } from "react-i18next";
import { AdminState } from "@/ui/AdminState";
import { ChartSkeleton, ListSkeleton } from "@/ui/skeletons";
import { adminApi } from "@/runtime/forge-client";
import { useTabs } from "@/runtime/tab-context";
import { dashboardViewData } from "./dashboard-view";

const LoginTrendChart = lazy(() =>
  import("@/ui/DashboardTrendChart").then((m) => ({
    default: m.LoginTrendChart,
  })),
);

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

export default function DashboardPage() {
  const { t, i18n } = useTranslation();
  const { openTab } = useTabs();
  const { data: identity } = useIdentity<{ name?: string; id?: string }>();
  const locale = i18n.language as "zh-CN" | "en-US";
  const dashboardQuery = useQuery({
    queryKey: adminQueryKeys.dashboard.stats(),
    queryFn: adminApi.dashboard,
    ...queryPolicy.page,
  });
  const monitorQuery = useQuery({
    queryKey: adminQueryKeys.dashboard.monitor(),
    queryFn: adminApi.monitor,
    ...queryPolicy.live,
  });
  const readyQuery = useQuery({
    queryKey: adminQueryKeys.dashboard.ready(),
    queryFn: adminApi.ready,
    ...queryPolicy.page,
  });
  const { refetch: refetchDashboard } = dashboardQuery;
  const { refetch: refetchMonitor } = monitorQuery;
  const { refetch: refetchReady } = readyQuery;
  const stats = dashboardQuery.data?.data ?? null;
  const monitor: MonitorSnapshot | null = monitorQuery.data ?? null;
  const dbOk = readyQuery.isError ? false : readyQuery.isSuccess ? true : null;
  const loading =
    dashboardQuery.isFetching ||
    monitorQuery.isFetching ||
    readyQuery.isFetching;
  const loadError = dashboardQuery.error
    ? dashboardQuery.error instanceof Error
      ? dashboardQuery.error.message
      : String(dashboardQuery.error)
    : null;
  const lastLoadedAt = dashboardQuery.dataUpdatedAt || null;
  const reload = useCallback(async () => {
    await Promise.all([
      refetchDashboard(),
      refetchMonitor(),
      refetchReady(),
    ]);
  }, [refetchDashboard, refetchMonitor, refetchReady]);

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
            onClick={() => void reload()}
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
          <button type="button" onClick={() => openTab("/system/users")}>
            <UserOutlined aria-hidden /> {t("dashboard.manageUsers")}
          </button>
          <button type="button" onClick={() => openTab("/monitor/audit")}>
            <AuditOutlined aria-hidden /> {t("dashboard.viewAudit")}
          </button>
          <button type="button" onClick={() => openTab("/system/depts")}>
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
              onClick={() => openTab(card.to)}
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

      {loadError && !stats ? (
        <AdminState
          tone="error"
          title={t("dashboard.loadFailed")}
          description={loadError}
          action={
            <Button onClick={() => void reload()}>{t("common.retry")}</Button>
          }
        />
      ) : null}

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
              onClick={() => openTab("/monitor/login-logs")}
            >
              {t("dashboard.viewAudit")}
              <ArrowRightOutlined aria-hidden />
            </button>
          </header>

          <div className="fa-chart-wrap" role="img" aria-label={t("dashboard.loginTrend")}>
            <p className="fa-sr-only">{trendSummary}</p>
            {!stats && loading ? (
              <ChartSkeleton />
            ) : trend.some((day) => day.success || day.failed) ? (
              <Suspense fallback={<ChartSkeleton />}>
                <LoginTrendChart
                  trend={trend}
                  onOpen={() => openTab("/monitor/login-logs")}
                />
              </Suspense>
            ) : loadError ? (
              <AdminState
                tone="error"
                title={t("dashboard.loadFailed")}
                description={loadError}
                action={
                  <Button onClick={() => void reload()}>{t("common.retry")}</Button>
                }
              />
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
              {dbOk === null
                ? t("dashboard.statusUnknown")
                : dbOk
                  ? t("dashboard.healthy")
                  : t("dashboard.attention")}
            </span>
          </header>

          <div className="fa-runtime-block">
            <span>{t("server.cpu")}</span>
            <strong>{monitor ? `${cpu.toFixed(1)}%` : "-"}</strong>
            <div
              className="fa-meter-track"
              role="progressbar"
              aria-label={t("server.cpu")}
              aria-valuenow={Math.round(cpu)}
              aria-valuemin={0}
              aria-valuemax={100}
            >
              <i style={{ transform: `scaleX(${Math.max(0, Math.min(cpu, 100)) / 100})` }} />
            </div>
          </div>
          <div className="fa-runtime-block">
            <span>{t("server.memory")}</span>
            <strong>{monitor ? `${memory}%` : "-"}</strong>
            <div
              className="fa-meter-track is-secondary"
              role="progressbar"
              aria-label={t("server.memory")}
              aria-valuenow={memory}
              aria-valuemin={0}
              aria-valuemax={100}
            >
              <i style={{ transform: `scaleX(${Math.max(0, Math.min(memory, 100)) / 100})` }} />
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
              onClick={() => openTab("/monitor/login-logs")}
            >
              {t("common.more")}
              <ArrowRightOutlined aria-hidden />
            </button>
          </header>

          <div className="fa-recent-login-feed">
            {!stats && loading ? (
              <ListSkeleton rows={4} />
            ) : recent.length ? (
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
            ) : loadError ? (
              <AdminState
                tone="error"
                title={t("dashboard.loadFailed")}
                description={loadError}
                action={
                    <Button onClick={() => void reload()}>{t("common.retry")}</Button>
                }
              />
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
            {!stats && loading ? (
              <ListSkeleton rows={4} />
            ) : roleData.length ? (
              roleData.slice(0, 6).map((entry) => (
                <button
                  type="button"
                  key={entry.id}
                  className="fa-role-row"
                  onClick={() => openTab("/system/roles")}
                >
                  <span className="fa-role-name">{entry.name}</span>
                  <span>{entry.value}</span>
                  <i aria-hidden style={{ width: `${(entry.value / rolePeak) * 100}%` }} />
                </button>
              ))
            ) : loadError ? (
              <AdminState
                tone="error"
                title={t("dashboard.loadFailed")}
                description={loadError}
              />
            ) : (
              <div className="fa-empty">{t("dashboard.noPermission")}</div>
            )}
          </div>
          <footer className="fa-role-foot">
            <span>{t("dashboard.roleHint")}</span>
            <button type="button" onClick={() => openTab("/system/roles")}>
              {t("dashboard.manageRoles")}
              <ArrowRightOutlined aria-hidden />
            </button>
          </footer>
        </section>
      </div>

    </div>
  );
}
