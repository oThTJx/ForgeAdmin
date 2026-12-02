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

const COLORS = ["#4f46e5", "#0ea5e9", "#14b8a6", "#f59e0b", "#f97316", "#84cc16"];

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
    { key: "users", label: tr("dashboard.users"), tip: tr("dashboard.usersTip"), icon: Users, to: "/system/users" },
    { key: "roles", label: tr("dashboard.roles"), tip: tr("dashboard.rolesTip"), icon: ShieldCheck, to: "/system/roles" },
    { key: "menus", label: tr("dashboard.menus"), tip: tr("dashboard.menusTip"), icon: LayoutDashboard, to: "/system/menus" },
    { key: "sessions", label: tr("dashboard.sessions"), tip: tr("dashboard.sessionsTip"), icon: Cloud, to: "/monitor/sessions" },
    { key: "login_today", label: tr("dashboard.loginToday"), tip: tr("dashboard.loginTodayTip"), icon: KeyRound, to: "/monitor/login-logs" },
    { key: "login_logs", label: tr("dashboard.loginLogs"), tip: tr("dashboard.loginLogsTip"), icon: Activity, to: "/monitor/login-logs" },
  ];

  const cpu = monitor?.cpu.usage_percent ?? 0;
  const memory = monitor ? percentUsed(monitor.memory.used, monitor.memory.total) : 0;
  const today = new Intl.DateTimeFormat(locale, { dateStyle: "full" }).format(new Date());

  return (
    <div className="space-y-5">
      <section className="relative overflow-hidden rounded-2xl border bg-gradient-to-br from-indigo-950 via-slate-900 to-slate-950 p-6 text-slate-100 shadow-lg lg:p-8">
        <div className="pointer-events-none absolute -right-24 -top-24 size-72 rounded-full bg-primary/30 blur-[100px]" />
        <div className="relative flex flex-wrap items-end justify-between gap-6">
          <div>
            <p className="text-xs uppercase tracking-[0.2em] text-slate-400">{today}</p>
            <h1 className="mt-2 text-3xl font-semibold tracking-tight text-white">
              {identity?.username ? tr("dashboard.welcome", { name: identity.username }) : tr("dashboard.welcomeBack")}
            </h1>
            <p className="mt-1 text-sm text-slate-300">{tr("dashboard.subtitle")}</p>
            <div className="mt-4 flex flex-wrap gap-2 text-xs">
              <span className="inline-flex items-center gap-1 rounded-full bg-white/10 px-2.5 py-1">
                <Database className="size-3.5" />
                {tr("server.db")}: {dbOk === null ? "-" : dbOk ? tr("dashboard.healthy") : tr("dashboard.attention")}
              </span>
              <span className="inline-flex items-center gap-1 rounded-full bg-white/10 px-2.5 py-1">
                <Cloud className="size-3.5" />
                {tr("dashboard.sessions")}: {stats.sessions ?? 0}
              </span>
              <span className="inline-flex items-center gap-1 rounded-full bg-white/10 px-2.5 py-1">
                <KeyRound className="size-3.5" />
                {tr("dashboard.loginToday")}: {stats.login_today ?? 0}
              </span>
            </div>
          </div>
          <div className="flex flex-wrap gap-2">
            <Button variant="secondary" size="sm" onClick={() => navigate("/system/users")}>
              <Users className="size-4" /> {tr("dashboard.manageUsers")}
            </Button>
            <Button variant="secondary" size="sm" onClick={() => navigate("/monitor/audit")}>
              <Activity className="size-4" /> {tr("dashboard.viewAudit")}
            </Button>
            <Button variant="secondary" size="sm" onClick={() => void load()}>
              <RefreshCw className={cn("size-4", loading && "animate-spin")} /> {tr("common.refresh")}
            </Button>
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
                  <span className="flex size-8 items-center justify-center rounded-lg bg-primary/10 text-primary">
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
                      <stop offset="5%" stopColor="var(--destructive)" stopOpacity={0.3} />
                      <stop offset="95%" stopColor="var(--destructive)" stopOpacity={0.02} />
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
                  <Area type="monotone" dataKey="failed" name={tr("loginLogs.failed")} stroke="var(--destructive)" fill="url(#fa-failed)" strokeWidth={2} />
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
