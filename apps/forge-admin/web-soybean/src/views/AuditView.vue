<script setup lang="ts">
import {
  auditRowsToCsv,
  downloadText,
  formatDateTime,
  type AuditQuery,
  type AuditRow,
} from "@forge/admin-core";
import { adminApi } from "../forge-client"
import { store, tr } from "../forge-store";
import { Download, RefreshCw, Search } from "lucide-vue-next";
import { NButton, NCard, NDataTable, NInput, NTag, useMessage, type DataTableColumns } from "naive-ui";
import { computed, h, onMounted, ref } from "vue";

const message = useMessage();
const rows = ref<AuditRow[]>([]);
const loading = ref(true);
const resource = ref("");
const action = ref("");
const actor = ref("");

async function load() {
  loading.value = true;
  const query: AuditQuery = {
    limit: 500,
    resource_id: resource.value || undefined,
    action: action.value || undefined,
    actor_user_id: actor.value || undefined,
  };
  try {
    const body = await adminApi.audit(query);
    rows.value = body.data ?? [];
  } catch (error) {
    message.error((error as Error).message);
  } finally {
    loading.value = false;
  }
}

function exportCsv() {
  downloadText(auditRowsToCsv(rows.value), "audit.csv", "text/csv;charset=utf-8");
  message.success(tr("common.saved"));
}

function exportJson() {
  downloadText(JSON.stringify(rows.value, null, 2), "audit.json", "application/json;charset=utf-8");
  message.success(tr("common.saved"));
}

const columns = computed<DataTableColumns<AuditRow>>(() => [
  {
    type: "expand",
    renderExpand: (row) =>
      h("pre", { class: "max-h-64 overflow-auto rounded-lg bg-app-bg p-3 text-xs" }, JSON.stringify({ before: row.before, after: row.after }, null, 2)),
  },
  { title: tr("common.time"), key: "at", width: 190, render: (row) => h("span", { class: "text-xs" }, formatDateTime(row.at, store.state.locale)) },
  { title: tr("audit.resource"), key: "resource_id", render: (row) => h(NTag, { size: "small", bordered: false }, () => row.resource_id) },
  { title: tr("audit.action"), key: "action", render: (row) => h(NTag, { size: "small", type: "info", bordered: false }, () => row.action) },
  { title: tr("audit.record"), key: "record_id", ellipsis: { tooltip: true }, render: (row) => h("code", { class: "text-xs" }, row.record_id ?? "-") },
  { title: tr("audit.actor"), key: "actor_user_id", ellipsis: true },
]);

onMounted(() => void load());
</script>

<template>
  <div class="space-y-4">
    <div class="flex flex-wrap items-end justify-between gap-2">
      <div>
        <h1 class="text-xl font-semibold">{{ tr("audit.title") }}</h1>
        <p class="mt-1 text-sm text-app-muted">{{ tr("audit.limitReached", { count: 500 }) }}</p>
      </div>
      <div class="flex flex-wrap gap-2">
        <NButton size="small" @click="load"><template #icon><RefreshCw class="size-4" /></template>{{ tr("common.refresh") }}</NButton>
        <NButton size="small" @click="exportCsv"><template #icon><Download class="size-4" /></template>{{ tr("audit.exportCsv") }}</NButton>
        <NButton size="small" @click="exportJson"><template #icon><Download class="size-4" /></template>{{ tr("audit.exportJson") }}</NButton>
      </div>
    </div>
    <NCard :bordered="false">
      <div class="flex flex-wrap items-end gap-3">
        <div class="w-44"><p class="mb-1 text-xs text-app-muted">{{ tr("audit.resource") }}</p><NInput v-model:value="resource" placeholder="orders / users" /></div>
        <div class="w-44"><p class="mb-1 text-xs text-app-muted">{{ tr("audit.action") }}</p><NInput v-model:value="action" placeholder="create / update" /></div>
        <div class="w-44"><p class="mb-1 text-xs text-app-muted">{{ tr("audit.actor") }}</p><NInput v-model:value="actor" /></div>
        <NButton type="primary" secondary @click="load"><template #icon><Search class="size-4" /></template>{{ tr("common.searchAction") }}</NButton>
      </div>
    </NCard>
    <NCard :bordered="false">
      <NDataTable :columns="columns" :data="rows" :loading="loading" :row-key="(row: AuditRow) => row.id" :scroll-x="1000" :pagination="{ pageSize: 20 }" />
    </NCard>
  </div>
</template>
