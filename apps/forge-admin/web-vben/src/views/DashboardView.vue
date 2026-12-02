<script setup lang="ts">
import {
  formatBytes,
  formatDateTime,
  formatUptime,
  percentUsed,
  type LoginLogRow,
  type MonitorSnapshot,
} from "@forge/admin-core";
import { adminApi, client } from "../forge-client"
import { store, tr } from "../forge-store";
import { Boxes, Cloud, Database, KeyRound, LayoutDashboard, RefreshCw, ShieldCheck, UserRound, Users } from "lucide-vue-next";
import { PieChart as PieChartIcon, TrendingUp } from "lucide-vue-next";
import { PieChart } from "echarts/charts";
import { GridComponent, LegendComponent, TooltipComponent } from "echarts/components";
import { use } from "echarts/core";
import { LineChart } from "echarts/charts";
import { CanvasRenderer } from "echarts/renderers";
import { computed, onMounted, ref } from "vue";
import { useRouter } from "vue-router";
import VChart from "vue-echarts";
import UiBadge from "../components/ui/UiBadge.vue";
import UiButton from "../components/ui/UiButton.vue";
import UiCard from "../components/ui/UiCard.vue";

use([CanvasRenderer, LineChart, PieChart, GridComponent, TooltipComponent, LegendComponent]);

type RoleRow = { id: string; name: string };
type UserRow = { id: string; role_ids?: string[] };

const router = useRouter();
const stats = ref<Record<string, number>>({});
const logs = ref<LoginLogRow[]>([]);
const roles = ref<RoleRow[]>([]);
const users = ref<UserRow[]>([]);
const monitor = ref<MonitorSnapshot | null>(null);
const dbOk = ref<boolean | null>(null);
const loading = ref(true);
const identity = computed(() => store.state.identity);
const locale = computed(() => store.state.locale);
const dark = store.isDark;

async function load() {
  loading.value = true;
  const [dashboard, loginLogs, roleRows, userRows, snapshot, ready] = await Promise.allSettled([
    adminApi.dashboard(),
    adminApi.loginLogs({ start: 0, limit: 200 }),
    client.get<{ data: RoleRow[] }>("/admin/roles?_limit=200"),
    client.get<{ data: UserRow[] }>("/admin/users?_limit=200"),
    adminApi.monitor(),
    adminApi.ready(),
  ]);
  if (dashboard.status === "fulfilled") stats.value = dashboard.value.data ?? {};
  logs.value = loginLogs.status === "fulfilled" ? (loginLogs.value.data ?? []) : [];
  roles.value = roleRows.status === "fulfilled" ? (roleRows.value.data ?? []) : [];
  users.value = userRows.status === "fulfilled" ? (userRows.value.data ?? []) : [];
  monitor.value = snapshot.status === "fulfilled" ? snapshot.value : null;
  dbOk.value = ready.status === "fulfilled";
  loading.value = false;
}

onMounted(() => void load());

const trend = computed(() => {
  const days = Array.from({ length: 7 }).map((_, index) => {
    const date = new Date();
    date.setDate(date.getDate() - (6 - index));
    return {
      key: `${date.getFullYear()}-${String(date.getMonth() + 1).padStart(2, "0")}-${String(date.getDate()).padStart(2, "0")}`,
      label: `${date.getMonth() + 1}/${date.getDate()}`,
      success: 0,
      failed: 0,
    };
  });
  const index = new Map(days.map((day, position) => [day.key, position]));
  for (const log of logs.value) {
    if (!log.at_unix) continue;
    const date = new Date(log.at_unix * 1000);
    const key = `${date.getFullYear()}-${String(date.getMonth() + 1).padStart(2, "0")}-${String(date.getDate()).padStart(2, "0")}`;
    const position = index.get(key);
    if (position === undefined) continue;
    if (log.success) days[position].success += 1;
    else days[position].failed += 1;
  }
  return days;
});

const roleData = computed(() => {
  const counts = new Map<string, number>();
  for (const user of users.value) {
    const ids = Array.isArray(user.role_ids) && user.role_ids.length ? user.role_ids : ["__none__"];
    for (const id of ids) counts.set(id, (counts.get(id) ?? 0) + 1);
  }
  const names = new Map(roles.value.map((role) => [role.id, role.name]));
  return [...counts.entries()].map(([id, value]) => ({
    name: id === "__none__" ? tr("dashboard.unassigned") : (names.get(id) ?? id),
    value,
  }));
});

const recent = computed(() =>
  [...logs.value]
    .filter((log) => log.at_unix)
    .sort((a, b) => (b.at_unix ?? 0) - (a.at_unix ?? 0))
    .slice(0, 6),
);

const axisColor = computed(() => (dark.value ? "#94a3b8" : "#64748b"));
const lineOption = computed(() => ({
  tooltip: { trigger: "axis" },
  grid: { left: 12, right: 12, top: 16, bottom: 4, containLabel: true },
  xAxis: {
    type: "category",
    boundaryGap: false,
    data: trend.value.map((day) => day.label),
    axisLine: { lineStyle: { color: axisColor.value } },
    axisLabel: { color: axisColor.value, fontSize: 11 },
  },
  yAxis: {
    type: "value",
    splitLine: { lineStyle: { color: dark.value ? "rgba(148,163,184,0.16)" : "rgba(148,163,184,0.25)" } },
    axisLabel: { color: axisColor.value, fontSize: 11 },
  },
  series: [
    {
      name: tr("loginLogs.success"),
      type: "line",
      smooth: true,
      symbol: "none",
      data: trend.value.map((day) => day.success),
      lineStyle: { color: "#4f46e5", width: 2 },
      areaStyle: { color: "rgba(79,70,229,0.16)" },
    },
    {
      name: tr("loginLogs.failed"),
      type: "line",
      smooth: true,
      symbol: "none",
      data: trend.value.map((day) => day.failed),
      lineStyle: { color: "#ef4444", width: 2 },
    },
  ],
}));

const pieOption = computed(() => ({
  tooltip: { trigger: "item" },
  color: ["#4f46e5", "#0ea5e9", "#14b8a6", "#f59e0b", "#f97316", "#84cc16"],
  series: [
    {
      type: "pie",
      radius: ["55%", "82%"],
      itemStyle: { borderRadius: 6, borderColor: dark.value ? "#111827" : "#ffffff", borderWidth: 2 },
      label: { show: false },
      data: roleData.value,
    },
  ],
}));

const cards = computed(() => [
  { key: "users", label: tr("dashboard.users"), tip: tr("dashboard.usersTip"), icon: Users, to: "/system/users" },
  { key: "roles", label: tr("dashboard.roles"), tip: tr("dashboard.rolesTip"), icon: ShieldCheck, to: "/system/roles" },
  { key: "menus", label: tr("dashboard.menus"), tip: tr("dashboard.menusTip"), icon: LayoutDashboard, to: "/system/menus" },
  { key: "sessions", label: tr("dashboard.sessions"), tip: tr("dashboard.sessionsTip"), icon: Cloud, to: "/monitor/sessions" },
  { key: "login_today", label: tr("dashboard.loginToday"), tip: tr("dashboard.loginTodayTip"), icon: KeyRound, to: "/monitor/login-logs" },
  { key: "login_logs", label: tr("dashboard.loginLogs"), tip: tr("dashboard.loginLogsTip"), icon: TrendingUp, to: "/monitor/login-logs" },
]);

const cpu = computed(() => monitor.value?.cpu.usage_percent ?? 0);
const memory = computed(() => (monitor.value ? percentUsed(monitor.value.memory.used, monitor.value.memory.total) : 0));
const today = computed(() => new Intl.DateTimeFormat(locale.value, { dateStyle: "full" }).format(new Date()));
</script>

<template>
  <div class="space-y-5">
    <section class="relative overflow-hidden rounded-2xl border bg-gradient-to-br from-indigo-950 via-slate-900 to-slate-950 p-6 text-slate-100 shadow-lg lg:p-8">
      <div class="pointer-events-none absolute -right-24 -top-24 size-72 rounded-full bg-primary/30 blur-[100px]" />
      <div class="relative flex flex-wrap items-end justify-between gap-6">
        <div>
          <p class="text-xs uppercase tracking-[0.2em] text-slate-400">{{ today }}</p>
          <h1 class="mt-2 text-3xl font-semibold tracking-tight text-white">
            {{ identity?.username ? tr("dashboard.welcome", { name: identity.username }) : tr("dashboard.welcomeBack") }}
          </h1>
          <p class="mt-1 text-sm text-slate-300">{{ tr("dashboard.subtitle") }}</p>
          <div class="mt-4 flex flex-wrap gap-2 text-xs">
            <span class="inline-flex items-center gap-1 rounded-full bg-white/10 px-2.5 py-1">
              <Database class="size-3.5" />
              {{ tr("server.db") }}: {{ dbOk === null ? "-" : dbOk ? tr("dashboard.healthy") : tr("dashboard.attention") }}
            </span>
            <span class="inline-flex items-center gap-1 rounded-full bg-white/10 px-2.5 py-1">
              <Cloud class="size-3.5" /> {{ tr("dashboard.sessions") }}: {{ stats.sessions ?? 0 }}
            </span>
            <span class="inline-flex items-center gap-1 rounded-full bg-white/10 px-2.5 py-1">
              <KeyRound class="size-3.5" /> {{ tr("dashboard.loginToday") }}: {{ stats.login_today ?? 0 }}
            </span>
          </div>
        </div>
        <div class="flex flex-wrap gap-2">
          <UiButton variant="secondary" size="sm" @click="router.push('/system/users')"><Users class="size-4" /> {{ tr("dashboard.manageUsers") }}</UiButton>
          <UiButton variant="secondary" size="sm" @click="router.push('/monitor/audit')"><ShieldCheck class="size-4" /> {{ tr("dashboard.viewAudit") }}</UiButton>
          <UiButton variant="secondary" size="sm" @click="load()"><RefreshCw class="size-4" :class="loading && 'animate-spin'" /> {{ tr("common.refresh") }}</UiButton>
        </div>
      </div>
    </section>

    <div class="grid gap-3 sm:grid-cols-2 lg:grid-cols-3 xl:grid-cols-6">
      <UiCard v-for="card in cards" :key="card.key" class="cursor-pointer p-4 transition-transform hover:-translate-y-0.5 hover:shadow-md" @click="router.push(card.to)">
        <div class="flex items-center justify-between">
          <span class="text-xs text-muted-foreground">{{ card.label }}</span>
          <span class="flex size-8 items-center justify-center rounded-lg bg-primary/10 text-primary">
            <component :is="card.icon" class="size-4" />
          </span>
        </div>
        <p class="mt-2 text-2xl font-semibold tracking-tight">{{ stats[card.key] ?? 0 }}</p>
        <p class="text-[11px] text-muted-foreground">{{ card.tip }}</p>
      </UiCard>
    </div>

    <div class="grid gap-4 xl:grid-cols-[1.7fr_1fr]">
      <UiCard class="p-5">
        <div class="mb-2 flex items-center justify-between">
          <h3 class="text-base font-semibold">{{ tr("dashboard.loginTrend") }}</h3>
          <UiBadge variant="outline">{{ tr("common.all") }}</UiBadge>
        </div>
        <div v-if="trend.some((day) => day.success || day.failed)" class="h-72 w-full"><VChart :option="lineOption" autoresize class="h-full w-full" /></div>
        <p v-else class="py-20 text-center text-sm text-muted-foreground">{{ tr("dashboard.noTrend") }}</p>
      </UiCard>
      <UiCard class="p-5">
        <h3 class="mb-2 text-base font-semibold">{{ tr("dashboard.userDistribution") }}</h3>
        <template v-if="roleData.length">
          <div class="h-56 w-full"><VChart :option="pieOption" autoresize class="h-full w-full" /></div>
          <div class="mt-2 flex flex-wrap gap-x-4 gap-y-1 text-xs text-muted-foreground">
            <span v-for="(entry, index) in roleData.slice(0, 6)" :key="entry.name" class="flex items-center gap-1.5">
              <i class="size-2 rounded-full" :style="{ background: ['#4f46e5', '#0ea5e9', '#14b8a6', '#f59e0b', '#f97316', '#84cc16'][index % 6] }" />
              {{ entry.name }} · {{ entry.value }}
            </span>
          </div>
        </template>
        <p v-else class="py-20 text-center text-sm text-muted-foreground">{{ tr("dashboard.noPermission") }}</p>
      </UiCard>
    </div>

    <div class="grid gap-4 xl:grid-cols-[1.7fr_1fr]">
      <UiCard class="p-5">
        <h3 class="mb-2 text-base font-semibold">{{ tr("dashboard.recentLogins") }}</h3>
        <div v-if="recent.length" class="divide-y divide-border">
          <div v-for="log in recent" :key="log.id" class="flex items-center justify-between gap-3 py-2.5">
            <div class="min-w-0">
              <p class="truncate text-sm font-medium">{{ log.username }}</p>
              <p class="text-xs text-muted-foreground">{{ log.entry ?? "admin" }}</p>
            </div>
            <div class="flex shrink-0 items-center gap-2">
              <UiBadge :variant="log.success ? 'success' : 'destructive'">{{ log.success ? tr("loginLogs.success") : tr("loginLogs.failed") }}</UiBadge>
              <span class="text-xs text-muted-foreground">{{ formatDateTime(log.at_unix, locale) }}</span>
            </div>
          </div>
        </div>
        <p v-else class="py-12 text-center text-sm text-muted-foreground">{{ tr("dashboard.noPermission") }}</p>
      </UiCard>
      <UiCard class="p-5">
        <h3 class="mb-3 text-base font-semibold">{{ tr("dashboard.systemStatus") }}</h3>
        <div class="space-y-4">
          <div>
            <div class="mb-1 flex justify-between text-xs"><span>{{ tr("server.cpu") }}</span><span>{{ cpu.toFixed(1) }}%</span></div>
            <div class="h-2 rounded-full bg-muted"><div class="h-2 rounded-full bg-primary" :style="{ width: `${cpu}%` }" /></div>
          </div>
          <div>
            <div class="mb-1 flex justify-between text-xs"><span>{{ tr("server.memory") }}</span><span>{{ memory }}%</span></div>
            <div class="h-2 rounded-full bg-muted"><div class="h-2 rounded-full bg-emerald-500" :style="{ width: `${memory}%` }" /></div>
          </div>
          <p class="text-xs text-muted-foreground">
            {{ monitor ? `${formatBytes(monitor.memory.used)} / ${formatBytes(monitor.memory.total)} · ${tr("server.uptime")} ${formatUptime(monitor.host.uptime_secs)}` : tr("dashboard.noPermission") }}
          </p>
        </div>
      </UiCard>
    </div>

    <div class="flex flex-wrap items-center gap-2 rounded-xl border bg-card px-4 py-3 text-xs text-muted-foreground">
      <UiBadge>{{ tr("dashboard.productDesc") }}</UiBadge>
      <span>{{ tr("dashboard.extensionTitle") }}</span>
      <span>{{ tr("dashboard.extensionValue") }}</span>
      <UserRound class="size-3.5" />
      <Boxes class="size-3.5" />
      <PieChartIcon class="size-3.5" />
    </div>
  </div>
</template>
