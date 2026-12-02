<script setup lang="ts">
import {
  formatBytes,
  formatDateTime,
  formatUptime,
  percentUsed,
  type MonitorSnapshot,
} from "@forge/admin-core";
import { adminApi } from "../forge-client"
import { store, tr } from "../forge-store";
import { RefreshCw } from "lucide-vue-next";
import { NButton, NCard, NDataTable, NDescriptions, NDescriptionsItem, NProgress, NTag, useMessage, type DataTableColumns } from "naive-ui";
import { computed, h, onBeforeUnmount, onMounted, ref } from "vue";

const message = useMessage();
const snapshot = ref<MonitorSnapshot | null>(null);
const dbOk = ref<boolean | null>(null);
const loading = ref(true);
const refreshedAt = ref(0);
let timer: number | undefined;

async function load() {
  loading.value = true;
  try {
    snapshot.value = await adminApi.monitor();
    refreshedAt.value = Date.now();
  } catch (error) {
    message.error((error as Error).message || tr("server.loadFailed"));
  } finally {
    loading.value = false;
  }
  try {
    await adminApi.ready();
    dbOk.value = true;
  } catch {
    dbOk.value = false;
  }
}

onMounted(() => {
  void load();
  timer = window.setInterval(() => void load(), 10_000);
});
onBeforeUnmount(() => {
  if (timer) window.clearInterval(timer);
});

const cpu = computed(() => snapshot.value?.cpu.usage_percent ?? 0);
const memory = computed(() => (snapshot.value ? percentUsed(snapshot.value.memory.used, snapshot.value.memory.total) : 0));

const diskColumns = computed<DataTableColumns<MonitorSnapshot["disks"][number]>>(() => [
  { title: tr("server.mount"), key: "mount" },
  { title: tr("server.fs"), key: "file_system" },
  { title: tr("server.total"), key: "total", render: (row) => formatBytes(row.total) },
  { title: tr("server.available"), key: "available", render: (row) => formatBytes(row.available) },
  {
    title: tr("server.usage"),
    key: "usage",
    width: 260,
    render: (row) =>
      h(NProgress, {
        percentage: percentUsed(row.total - row.available, row.total),
        height: 8,
        status: percentUsed(row.total - row.available, row.total) > 85 ? "error" : "default",
        "show-indicator": false,
      }),
  },
]);
</script>

<template>
  <div class="space-y-4">
    <div class="flex items-center justify-between">
      <div>
        <h1 class="text-xl font-semibold">{{ tr("server.title") }}</h1>
        <p class="mt-1 text-sm text-app-muted">{{ tr("server.autoRefresh") }}</p>
      </div>
      <NButton size="small" @click="load"><template #icon><RefreshCw class="size-4" /></template>{{ tr("common.refresh") }}</NButton>
    </div>
    <div class="grid gap-3 md:grid-cols-3">
      <NCard :bordered="false">
        <p class="text-sm font-medium">{{ tr("server.cpu") }}</p>
        <p class="mt-2 text-3xl font-semibold">{{ loading ? "-" : `${cpu.toFixed(1)}%` }}</p>
        <NProgress :percentage="cpu" :height="8" :show-indicator="false" class="mt-3" />
        <p class="mt-2 text-xs text-app-muted">{{ tr("server.cores") }}: {{ snapshot?.cpu.cores ?? "-" }} · {{ snapshot?.cpu.brand ?? "-" }}</p>
      </NCard>
      <NCard :bordered="false">
        <p class="text-sm font-medium">{{ tr("server.memory") }}</p>
        <p class="mt-2 text-3xl font-semibold">{{ loading ? "-" : `${memory}%` }}</p>
        <NProgress :percentage="memory" :height="8" :show-indicator="false" class="mt-3" />
        <p class="mt-2 text-xs text-app-muted">{{ snapshot ? `${formatBytes(snapshot.memory.used)} / ${formatBytes(snapshot.memory.total)}` : "-" }}</p>
      </NCard>
      <NCard :bordered="false">
        <p class="text-sm font-medium">{{ tr("server.process") }}</p>
        <p class="mt-2 text-3xl font-semibold">{{ snapshot ? formatBytes(snapshot.process.rss_bytes) : "-" }}</p>
        <p class="mt-2 text-xs text-app-muted">{{ tr("server.cpuUsage") }}: {{ snapshot ? `${snapshot.process.cpu_percent.toFixed(1)}%` : "-" }} · {{ tr("server.threads") }}: {{ snapshot?.process.threads ?? "-" }}</p>
      </NCard>
    </div>
    <NCard :bordered="false">
      <template #header>
        <div class="flex flex-wrap items-center justify-between gap-2">
          <span class="font-semibold">{{ tr("server.host") }}</span>
          <div class="flex items-center gap-2 text-xs text-app-muted">
            <span>{{ tr("server.refreshedAt", { time: formatDateTime(refreshedAt, store.state.locale) }) }}</span>
            <NTag v-if="dbOk !== null" size="small" :type="dbOk ? 'success' : 'error'" :bordered="false">{{ dbOk ? tr("server.dbOk") : tr("server.dbDown") }}</NTag>
          </div>
        </div>
      </template>
      <NDescriptions :column="3" label-placement="top">
        <NDescriptionsItem :label="tr('server.hostname')">{{ snapshot?.host.name ?? "-" }}</NDescriptionsItem>
        <NDescriptionsItem :label="tr('server.os')">{{ snapshot?.host.os ?? "-" }}</NDescriptionsItem>
        <NDescriptionsItem :label="tr('server.kernel')">{{ snapshot?.host.kernel ?? "-" }}</NDescriptionsItem>
        <NDescriptionsItem :label="tr('server.arch')">{{ snapshot?.host.arch ?? "-" }}</NDescriptionsItem>
        <NDescriptionsItem :label="tr('server.uptime')">{{ snapshot ? formatUptime(snapshot.host.uptime_secs) : "-" }}</NDescriptionsItem>
        <NDescriptionsItem :label="tr('server.db')">{{ dbOk === null ? "-" : dbOk ? tr("server.dbOk") : tr("server.dbDown") }}</NDescriptionsItem>
      </NDescriptions>
    </NCard>
    <NCard :bordered="false" :title="tr('server.disks')">
      <NDataTable :columns="diskColumns" :data="snapshot?.disks ?? []" :row-key="(row: MonitorSnapshot['disks'][number]) => row.mount" :pagination="false" />
    </NCard>
  </div>
</template>
