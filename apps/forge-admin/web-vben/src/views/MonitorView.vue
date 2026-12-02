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
import { Cpu, Gauge, HardDrive, MemoryStick, RefreshCw, Server } from "lucide-vue-next";
import { computed, onBeforeUnmount, onMounted, ref } from "vue";
import { toast } from "vue-sonner";
import PageHeader from "../components/PageHeader.vue";
import UiBadge from "../components/ui/UiBadge.vue";
import UiButton from "../components/ui/UiButton.vue";
import UiCard from "../components/ui/UiCard.vue";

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
    toast.error((error as Error).message || tr("server.loadFailed"));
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
</script>

<template>
  <div class="space-y-4">
    <PageHeader :title="tr('server.title')" :description="tr('server.autoRefresh')">
      <template #actions>
        <UiButton variant="outline" size="sm" @click="load"><RefreshCw class="size-4" /> {{ tr("common.refresh") }}</UiButton>
      </template>
    </PageHeader>
    <div class="grid gap-3 md:grid-cols-3">
      <UiCard class="p-5">
        <p class="flex items-center gap-2 text-sm font-medium"><Cpu class="size-4 text-primary" /> {{ tr("server.cpu") }}</p>
        <p class="mt-2 text-3xl font-semibold">{{ loading ? "-" : `${cpu.toFixed(1)}%` }}</p>
        <div class="mt-3 h-2 rounded-full bg-muted"><div class="h-2 rounded-full bg-primary" :style="{ width: `${cpu}%` }" /></div>
        <p class="mt-2 text-xs text-muted-foreground">{{ tr("server.cores") }}: {{ snapshot?.cpu.cores ?? "-" }} · {{ snapshot?.cpu.brand ?? "-" }}</p>
      </UiCard>
      <UiCard class="p-5">
        <p class="flex items-center gap-2 text-sm font-medium"><MemoryStick class="size-4 text-emerald-500" /> {{ tr("server.memory") }}</p>
        <p class="mt-2 text-3xl font-semibold">{{ loading ? "-" : `${memory}%` }}</p>
        <div class="mt-3 h-2 rounded-full bg-muted"><div class="h-2 rounded-full bg-emerald-500" :style="{ width: `${memory}%` }" /></div>
        <p class="mt-2 text-xs text-muted-foreground">{{ snapshot ? `${formatBytes(snapshot.memory.used)} / ${formatBytes(snapshot.memory.total)}` : "-" }}</p>
      </UiCard>
      <UiCard class="p-5">
        <p class="flex items-center gap-2 text-sm font-medium"><Gauge class="size-4 text-amber-500" /> {{ tr("server.process") }}</p>
        <p class="mt-2 text-3xl font-semibold">{{ snapshot ? formatBytes(snapshot.process.rss_bytes) : "-" }}</p>
        <p class="mt-2 text-xs text-muted-foreground">{{ tr("server.cpuUsage") }}: {{ snapshot ? `${snapshot.process.cpu_percent.toFixed(1)}%` : "-" }} · {{ tr("server.threads") }}: {{ snapshot?.process.threads ?? "-" }}</p>
      </UiCard>
    </div>
    <UiCard class="p-5">
      <div class="flex flex-wrap items-center justify-between gap-2">
        <p class="flex items-center gap-2 text-sm font-medium"><Server class="size-4" /> {{ tr("server.host") }}</p>
        <div class="flex items-center gap-2 text-xs text-muted-foreground">
          <span>{{ tr("server.refreshedAt", { time: formatDateTime(refreshedAt, store.state.locale) }) }}</span>
          <UiBadge v-if="dbOk !== null" :variant="dbOk ? 'success' : 'destructive'">{{ dbOk ? tr("server.dbOk") : tr("server.dbDown") }}</UiBadge>
        </div>
      </div>
      <div class="mt-4 grid gap-4 text-sm sm:grid-cols-2 lg:grid-cols-3">
        <div><p class="text-xs text-muted-foreground">{{ tr("server.hostname") }}</p><p class="mt-0.5 font-medium">{{ snapshot?.host.name ?? "-" }}</p></div>
        <div><p class="text-xs text-muted-foreground">{{ tr("server.os") }}</p><p class="mt-0.5 font-medium">{{ snapshot?.host.os ?? "-" }}</p></div>
        <div><p class="text-xs text-muted-foreground">{{ tr("server.kernel") }}</p><p class="mt-0.5 font-medium">{{ snapshot?.host.kernel ?? "-" }}</p></div>
        <div><p class="text-xs text-muted-foreground">{{ tr("server.arch") }}</p><p class="mt-0.5 font-medium">{{ snapshot?.host.arch ?? "-" }}</p></div>
        <div><p class="text-xs text-muted-foreground">{{ tr("server.uptime") }}</p><p class="mt-0.5 font-medium">{{ snapshot ? formatUptime(snapshot.host.uptime_secs) : "-" }}</p></div>
        <div><p class="text-xs text-muted-foreground">{{ tr("server.db") }}</p><p class="mt-0.5 font-medium">{{ dbOk === null ? "-" : dbOk ? tr("server.dbOk") : tr("server.dbDown") }}</p></div>
      </div>
    </UiCard>
    <UiCard class="overflow-hidden">
      <p class="flex items-center gap-2 border-b px-5 py-3 text-sm font-medium"><HardDrive class="size-4" /> {{ tr("server.disks") }}</p>
      <table class="w-full text-sm">
        <thead>
          <tr class="border-b bg-muted/40">
            <th class="px-4 py-2 text-left text-xs text-muted-foreground">{{ tr("server.mount") }}</th>
            <th class="px-4 py-2 text-left text-xs text-muted-foreground">{{ tr("server.fs") }}</th>
            <th class="px-4 py-2 text-left text-xs text-muted-foreground">{{ tr("server.total") }}</th>
            <th class="px-4 py-2 text-left text-xs text-muted-foreground">{{ tr("server.available") }}</th>
            <th class="px-4 py-2 text-left text-xs text-muted-foreground">{{ tr("server.usage") }}</th>
          </tr>
        </thead>
        <tbody>
          <tr v-for="disk in snapshot?.disks ?? []" :key="disk.mount" class="border-b">
            <td class="px-4 py-2">{{ disk.mount }}</td>
            <td class="px-4 py-2">{{ disk.file_system }}</td>
            <td class="px-4 py-2">{{ formatBytes(disk.total) }}</td>
            <td class="px-4 py-2">{{ formatBytes(disk.available) }}</td>
            <td class="px-4 py-2">
              <div class="flex items-center gap-2">
                <div class="h-1.5 w-32 rounded-full bg-muted"><div class="h-1.5 rounded-full" :class="percentUsed(disk.total - disk.available, disk.total) > 85 ? 'bg-destructive' : 'bg-primary'" :style="{ width: `${percentUsed(disk.total - disk.available, disk.total)}%` }" /></div>
                <span class="text-xs text-muted-foreground">{{ percentUsed(disk.total - disk.available, disk.total) }}%</span>
              </div>
            </td>
          </tr>
          <tr v-if="!snapshot?.disks.length"><td colspan="5" class="px-4 py-12 text-center text-sm text-muted-foreground">{{ tr("server.noDisks") }}</td></tr>
        </tbody>
      </table>
    </UiCard>
  </div>
</template>
