import {
  formatBytes,
  formatDateTime,
  formatUptime,
  percentUsed,
  type LoginLogRow,
  type MonitorSnapshot,
} from "@forge/admin-core";
import {
  Activity,
  Boxes,
  Cloud,
  Database,
  FolderOpen,
  KeyRound,
  LayoutDashboard,
  RefreshCw,
  ShieldCheck,
  UserRound,
  Users,
} from "lucide-react";
import { useCallback, useEffect, useMemo, useState } from "react";
import { useNavigate } from "react-router";
import {
  Area,
  AreaChart,
  CartesianGrid,
  Cell,
  Pie,
  PieChart,
  ResponsiveContainer,
  Tooltip as RechartsTooltip,
  XAxis,
  YAxis,
} from "recharts";
import { toast } from "sonner";
import { Badge, Button, Card, CardContent, CardHeader, CardTitle, Skeleton } from "../components/ui";
import { adminApi, client } from "../lib/api";
import { useAdmin } from "../lib/admin";
import { cn } from "../lib/utils";

type RoleRow = { id: string; name: string };
type UserRow = { id: string; role_ids?: string[] };

const COLORS = ["#465fff", "#7592ff", "#12b76a", "#f79009", "#0ba5ec", "#7a5af8"];

function daysBack(count: number) {
  return Array.from({ length: count }).map((_, index) => {
    const date = new Date();
    date.setDate(date.getDate() - (count - 1 - index));
    const key = `${date.getFullYear()}-${String(date.getMonth() + 1).padStart(2, "0")}-${String(date.getDate()).padStart(2, "0")}`;
    return { key, label: `${date.getMonth() + 1}/${date.getDate()}` };
  });
}

export function DashboardPage() {
  const { tr, locale, identity } = useAdmin();
  const navigate = useNavigate();
  const [stats, setStats] = useState<Record<string, number>>({});
  const [logs, setLogs] = useState<LoginLogRow[]>([]);
  const [roles, setRoles] = useState<RoleRow[]>([]);
  const [users, setUsers] = useState<UserRow[]>([]);
  const [monitor, setMonitor] = useState<MonitorSnapshot | null>(null);
  const [dbOk, setDbOk] = useState<boolean | null>(null);
  const [loading, setLoading] = useState(true);

  const load = useCallback(async () => {
    setLoading(true);
    const [dashboard, loginLogs, roleRows, userRows, snapshot, ready] = await Promise.allSettled([
      adminApi.dashboard(),
      adminApi.loginLogs({ start: 0, limit: 200 }),
      client.get<{ data: RoleRow[] }>("/admin/roles?_limit=200"),
      client.get<{ data: UserRow[] }>("/admin/users?_limit=200"),
      adminApi.monitor(),
      adminApi.ready(),
    ]);
    if (dashboard.status === "fulfilled") setStats(dashboard.value.data ?? {});
    else toast.error((dashboard.reason as Error).message || tr("dashboard.loadFailed"));
    setLogs(loginLogs.status === "fulfilled" ? (loginLogs.value.data ?? []) : []);
    setRoles(roleRows.status === "fulfilled" ? (roleRows.value.data ?? []) : []);
    setUsers(userRows.status === "fulfilled" ? (userRows.value.data ?? []) : []);
    setMonitor(snapshot.status === "fulfilled" ? snapshot.value : null);
    setDbOk(ready.status === "fulfilled");
    setLoading(false);
  }, [tr]);

  useEffect(() => {
    void load();
  }, [load]);

  const trend = useMemo(() => {
    const days = daysBack(7);
    const index = new Map(days.map((day) => [day.key, day]));
    const data = days.map((day) => ({ label: day.label, success: 0, failed: 0 }));
    for (const log of logs) {
      if (!log.at_unix) continue;
      const date = new Date(log.at_unix * 1000);
      const key = `${date.getFullYear()}-${String(date.getMonth() + 1).padStart(2, "0")}-${String(date.getDate()).padStart(2, "0")}`;
      const day = index.get(key);
      if (!day) continue;
      const entry = data[days.indexOf(day)];
      if (log.success) entry.success += 1;
      else entry.failed += 1;
    }
    return data;
  }, [logs]);

  const roleData = useMemo(() => {
    const counts = new Map<string, number>();
    for (const user of users) {
      const ids = Array.isArray(user.role_ids) && user.role_ids.length ? user.role_ids : ["__none__"];
      for (const id of ids) counts.set(id, (counts.get(id) ?? 0) + 1);
    }
    const names = new Map(roles.map((role) => [role.id, role.name]));
    return [...counts.entries()].map(([id, value]) => ({
      name: id === "__none__" ? tr("dashboard.unassigned") : (names.get(id) ?? id),
      value,
    }));
  }, [roles, users, tr]);

  const recent = useMemo(
    () =>
      [...logs]
        .filter((log) => log.at_unix)
        .sort((a, b) => (b.at_unix ?? 0) - (a.at_unix ?? 0))
        .slice(0, 6),
    [logs],
  );

  const cards = [
    { key: "users", label: tr("dashboard.users"), tip: tr("dashboard.usersTip"), icon: Users, to: "/system/users", tone: "bg-[#ecf3ff] text-[#465fff] dark:bg-[#25304a] dark:text-[#7592ff]" },
    { key: "roles", label: tr("dashboard.roles"), tip: tr("dashboard.rolesTip"), icon: ShieldCheck, to: "/system/roles", tone: "bg-[#f4f3ff] text-[#7a5af8] dark:bg-[#2a2643] dark:text-[#a48afb]" },
    { key: "menus", label: tr("dashboard.menus"), tip: tr("dashboard.menusTip"), icon: LayoutDashboard, to: "/system/menus", tone: "bg-[#ecfdf3] text-[#12b76a] dark:bg-[#1d3a2d] dark:text-[#47cd89]" },
    { key: "sessions", label: tr("dashboard.sessions"), tip: tr("dashboard.sessionsTip"), icon: Cloud, to: "/monitor/sessions", tone: "bg-[#ecfdff] text-[#0ba5ec] dark:bg-[#1a333d] dark:text-[#36bffa]" },
    { key: "login_today", label: tr("dashboard.loginToday"), tip: tr("dashboard.loginTodayTip"), icon: KeyRound, to: "/monitor/login-logs", tone: "bg-[#fff6e8] text-[#f79009] dark:bg-[#3a2c17] dark:text-[#fdb022]" },
    { key: "login_logs", label: tr("dashboard.loginLogs"), tip: tr("dashboard.loginLogsTip"), icon: Activity, to: "/monitor/login-logs", tone: "bg-[#fff1f3] text-[#f04438] dark:bg-[#3a1e22] dark:text-[#f97066]" },
  ];

  const cpu = monitor?.cpu.usage_percent ?? 0;
  const memory = monitor ? percentUsed(monitor.memory.used, monitor.memory.total) : 0;
  const today = new Intl.DateTimeFormat(locale, { dateStyle: "full" }).format(new Date());

  return (
    <div className="space-y-5">
      <section className="grid gap-4 xl:grid-cols-[1.65fr_1fr]">
        <div className="rounded-xl border bg-card p-6">
          <div className="flex flex-wrap items-start justify-between gap-4">
            <div>
              <p className="text-xs font-medium uppercase tracking-[0.18em] text-muted-foreground">{today}</p>
              <h1 className="mt-2 text-2xl font-semibold tracking-tight">
                {identity?.username ? tr("dashboard.welcome", { name: identity.username }) : tr("dashboard.welcomeBack")}
              </h1>
              <p className="mt-1 text-sm text-muted-foreground">{tr("dashboard.subtitle")}</p>
            </div>
            <Badge variant={dbOk === false ? "destructive" : "success"}>
              <Database className="mr-1 size-3" />
              {tr("server.db")}: {dbOk === null ? "-" : dbOk ? tr("dashboard.healthy") : tr("dashboard.attention")}
            </Badge>
          </div>
          <div className="mt-5 flex flex-wrap gap-2">
            <Button size="sm" onClick={() => navigate("/system/users")}>
              <Users className="size-4" /> {tr("dashboard.manageUsers")}
            </Button>
            <Button variant="outline" size="sm" onClick={() => navigate("/monitor/audit")}>
              <Activity className="size-4" /> {tr("dashboard.viewAudit")}
            </Button>
            <Button variant="outline" size="sm" onClick={() => void load()}>
              <RefreshCw className={cn("size-4", loading && "animate-spin")} /> {tr("common.refresh")}
            </Button>
          </div>
          <div className="mt-5 flex flex-wrap gap-x-6 gap-y-2 border-t pt-4 text-xs text-muted-foreground">
            <span><b className="text-base font-semibold text-foreground">{stats.sessions ?? 0}</b> {tr("dashboard.sessions")}</span>
            <span><b className="text-base font-semibold text-foreground">{stats.login_today ?? 0}</b> {tr("dashboard.loginToday")}</span>
            <span><b className="text-base font-semibold text-foreground">{stats.login_logs ?? 0}</b> {tr("dashboard.loginLogs")}</span>
          </div>
        </div>
        <div className="relative overflow-hidden rounded-xl bg-gradient-to-br from-[#465fff] to-[#7592ff] p-6 text-white">
          <div className="pointer-events-none absolute -right-10 -top-10 size-40 rounded-full bg-white/15 blur-2xl" />
          <p className="text-xs uppercase tracking-[0.2em] text-white/70">System</p>
          <h2 className="mt-2 text-xl font-semibold">运行状态</h2>
          <p className="mt-1 text-sm text-white/80">
            CPU {cpu.toFixed(1)}% · 内存 {memory}% · {monitor ? formatUptime(monitor.host.uptime_secs) : "-"}
          </p>
          <div className="mt-4 grid grid-cols-2 gap-2 text-xs">
            <button type="button" className="rounded-lg bg-white/10 px-3 py-2 text-left transition-colors hover:bg-white/20" onClick={() => navigate("/ops/jobs")}>{tr("jobs.title")}</button>
            <button type="button" className="rounded-lg bg-white/10 px-3 py-2 text-left transition-colors hover:bg-white/20" onClick={() => navigate("/system/depts")}>{tr("depts.title")}</button>
            <button type="button" className="rounded-lg bg-white/10 px-3 py-2 text-left transition-colors hover:bg-white/20" onClick={() => navigate("/ops/files")}>{tr("files.title")}</button>
            <button type="button" className="rounded-lg bg-white/10 px-3 py-2 text-left transition-colors hover:bg-white/20" onClick={() => navigate("/system/params")}>{tr("params.title")}</button>
          </div>
        </div>
      </section>

      <div className="grid gap-3 sm:grid-cols-2 lg:grid-cols-3 xl:grid-cols-6">
        {cards.map((card) => {
          const Icon = card.icon;
          return (
            <Card
              key={card.key}
              className="cursor-pointer transition-transform hover:-translate-y-0.5 hover:shadow-md"
              onClick={() => navigate(card.to)}
            >
              <CardContent className="p-4">
                <div className="flex items-center justify-between">
                  <span className="text-xs text-muted-foreground">{card.label}</span>
                  <span className={cn("flex size-9 items-center justify-center rounded-lg", card.tone)}>
                    <Icon className="size-4" />
                  </span>
                </div>
                <div className="mt-2 text-2xl font-semibold tracking-tight">
                  {loading ? <Skeleton className="h-7 w-12" /> : (stats[card.key] ?? 0)}
                </div>
                <p className="text-[11px] text-muted-foreground">{card.tip}</p>
              </CardContent>
            </Card>
          );
        })}
      </div>

      <div className="grid gap-4 xl:grid-cols-[1.7fr_1fr]">
        <Card>
          <CardHeader className="flex-row items-center justify-between">
            <CardTitle>{tr("dashboard.loginTrend")}</CardTitle>
            <Badge variant="outline">{tr("common.all")}</Badge>
          </CardHeader>
          <CardContent>
            {trend.some((day) => day.success || day.failed) ? (
              <ResponsiveContainer width="100%" height={280}>
                <AreaChart data={trend} margin={{ top: 8, right: 12, left: -18, bottom: 0 }}>
                  <defs>
                    <linearGradient id="fa-success" x1="0" y1="0" x2="0" y2="1">
                      <stop offset="5%" stopColor="var(--primary)" stopOpacity={0.35} />
                      <stop offset="95%" stopColor="var(--primary)" stopOpacity={0.02} />
                    </linearGradient>
                    <linearGradient id="fa-failed" x1="0" y1="0" x2="0" y2="1">
                      <stop offset="5%" stopColor="#f79009" stopOpacity={0.25} />
                      <stop offset="95%" stopColor="#f79009" stopOpacity={0.02} />
                    </linearGradient>
                  </defs>
                  <CartesianGrid strokeDasharray="3 3" stroke="var(--border)" vertical={false} />
                  <XAxis dataKey="label" tick={{ fontSize: 11 }} stroke="var(--muted-foreground)" />
                  <YAxis allowDecimals={false} tick={{ fontSize: 11 }} stroke="var(--muted-foreground)" />
                  <RechartsTooltip
                    contentStyle={{
                      background: "var(--popover)",
                      border: "1px solid var(--border)",
                      borderRadius: 10,
                      fontSize: 12,
                    }}
                  />
                  <Area type="monotone" dataKey="success" name={tr("loginLogs.success")} stroke="var(--primary)" fill="url(#fa-success)" strokeWidth={2} />
                  <Area type="monotone" dataKey="failed" name={tr("loginLogs.failed")} stroke="#f79009" fill="url(#fa-failed)" strokeWidth={2} />
                </AreaChart>
              </ResponsiveContainer>
            ) : (
              <p className="py-20 text-center text-sm text-muted-foreground">{tr("dashboard.noTrend")}</p>
            )}
          </CardContent>
        </Card>

        <Card>
          <CardHeader>
            <CardTitle>{tr("dashboard.userDistribution")}</CardTitle>
          </CardHeader>
          <CardContent>
            {roleData.length ? (
              <>
                <ResponsiveContainer width="100%" height={220}>
                  <PieChart>
                    <Pie data={roleData} dataKey="value" nameKey="name" innerRadius={56} outerRadius={86} paddingAngle={3}>
                      {roleData.map((entry, index) => (
                        <Cell key={entry.name} fill={COLORS[index % COLORS.length]} />
                      ))}
                    </Pie>
                    <RechartsTooltip
                      contentStyle={{
                        background: "var(--popover)",
                        border: "1px solid var(--border)",
                        borderRadius: 10,
                        fontSize: 12,
                      }}
                    />
                  </PieChart>
                </ResponsiveContainer>
                <div className="flex flex-wrap gap-x-4 gap-y-1 text-xs text-muted-foreground">
                  {roleData.slice(0, 6).map((entry, index) => (
                    <span key={entry.name} className="flex items-center gap-1.5">
                      <i className="size-2 rounded-full" style={{ background: COLORS[index % COLORS.length] }} />
                      {entry.name} · {entry.value}
                    </span>
                  ))}
                </div>
              </>
            ) : (
              <p className="py-20 text-center text-sm text-muted-foreground">{tr("dashboard.noPermission")}</p>
            )}
          </CardContent>
        </Card>
      </div>

      <div className="grid gap-4 xl:grid-cols-[1.7fr_1fr]">
        <Card>
          <CardHeader>
            <CardTitle>{tr("dashboard.recentLogins")}</CardTitle>
          </CardHeader>
          <CardContent className="divide-y divide-border">
            {recent.length ? (
              recent.map((log) => (
                <div key={log.id} className="flex items-center justify-between gap-3 py-2.5">
                  <div className="min-w-0">
                    <p className="truncate text-sm font-medium">{log.username}</p>
                    <p className="text-xs text-muted-foreground">{log.entry ?? "admin"}</p>
                  </div>
                  <div className="flex shrink-0 items-center gap-2">
                    <Badge variant={log.success ? "success" : "destructive"}>
                      {log.success ? tr("loginLogs.success") : tr("loginLogs.failed")}
                    </Badge>
                    <span className="text-xs text-muted-foreground">{formatDateTime(log.at_unix, locale)}</span>
                  </div>
                </div>
              ))
            ) : (
              <p className="py-12 text-center text-sm text-muted-foreground">{tr("dashboard.noPermission")}</p>
            )}
          </CardContent>
        </Card>
        <Card>
          <CardHeader>
            <CardTitle>{tr("dashboard.systemStatus")}</CardTitle>
          </CardHeader>
          <CardContent className="space-y-4">
            <div><div className="mb-1 flex justify-between text-xs"><span>{tr("server.cpu")}</span><span>{cpu.toFixed(1)}%</span></div><div className="h-2 rounded-full bg-muted"><div className="h-2 rounded-full bg-primary" style={{ width: `${cpu}%` }} /></div></div>
            <div><div className="mb-1 flex justify-between text-xs"><span>{tr("server.memory")}</span><span>{memory}%</span></div><div className="h-2 rounded-full bg-muted"><div className="h-2 rounded-full bg-emerald-500" style={{ width: `${memory}%` }} /></div></div>
            <p className="text-xs text-muted-foreground">
              {monitor
                ? `${formatBytes(monitor.memory.used)} / ${formatBytes(monitor.memory.total)} · ${tr("server.uptime")} ${formatUptime(monitor.host.uptime_secs)}`
                : tr("dashboard.noPermission")}
            </p>
          </CardContent>
        </Card>
      </div>

      <div className="flex flex-wrap items-center gap-2 rounded-xl border bg-card px-4 py-3 text-xs text-muted-foreground">
        <Badge>{tr("dashboard.productDesc")}</Badge>
        <span>{tr("dashboard.extensionTitle")}</span>
        <span>{tr("dashboard.extensionValue")}</span>
        <FolderOpen className="size-3.5" />
        <UserRound className="size-3.5" />
        <Boxes className="size-3.5" />
      </div>
    </div>
  );
}
