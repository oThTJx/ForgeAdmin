<script setup lang="ts">
import { formatDateTime, type LoginLogRow } from "@forge/admin-core";
import { adminApi } from "../forge-client"
import { store, tr } from "../forge-store";
import { RefreshCw, Search } from "lucide-vue-next";
import { NButton, NCard, NDataTable, NInput, NTag, useMessage, type DataTableColumns } from "naive-ui";
import { computed, h, onMounted, ref } from "vue";

const message = useMessage();
const rows = ref<LoginLogRow[]>([]);
const total = ref(0);
const loading = ref(true);
const q = ref("");
const applied = ref("");
const page = ref(1);
const pageSize = ref(20);

async function load() {
  loading.value = true;
  try {
    const body = await adminApi.loginLogs({ start: (page.value - 1) * pageSize.value, limit: pageSize.value, q: applied.value || undefined });
    rows.value = body.data ?? [];
    total.value = body.total ?? 0;
  } catch (error) {
    message.error((error as Error).message);
  } finally {
    loading.value = false;
  }
}

function apply() {
  applied.value = q.value;
  page.value = 1;
  void load();
}

const pagination = computed(() => ({
  page: page.value,
  pageSize: pageSize.value,
  itemCount: total.value,
  showSizePicker: true,
  pageSizes: [10, 20, 50, 100],
}));

const columns = computed<DataTableColumns<LoginLogRow>>(() => [
  { title: tr("loginLogs.username"), key: "username" },
  { title: tr("loginLogs.result"), key: "success", width: 110, render: (row) => h(NTag, { size: "small", type: row.success ? "success" : "error", bordered: false }, () => (row.success ? tr("loginLogs.success") : tr("loginLogs.failed"))) },
  { title: tr("common.message"), key: "message", ellipsis: { tooltip: true }, render: (row) => h("span", { class: "text-app-muted" }, row.message ?? "-") },
  { title: tr("loginLogs.entry"), key: "entry", width: 120, render: (row) => (row.entry ? h(NTag, { size: "small", bordered: false }, () => row.entry) : "-") },
  { title: tr("common.time"), key: "at_unix", width: 190, render: (row) => h("span", { class: "text-xs" }, formatDateTime(row.at_unix, store.state.locale)) },
]);

onMounted(() => void load());
</script>

<template>
  <div class="space-y-4">
    <div class="flex flex-wrap items-center justify-between gap-2">
      <h1 class="text-xl font-semibold">{{ tr("loginLogs.title") }}</h1>
      <NButton size="small" @click="load"><template #icon><RefreshCw class="size-4" /></template>{{ tr("common.refresh") }}</NButton>
    </div>
    <div class="flex items-center gap-2">
      <NInput v-model:value="q" class="w-64" :placeholder="tr('common.searchPlaceholder')" @keydown.enter="apply">
        <template #prefix><Search class="size-4 text-app-muted" /></template>
      </NInput>
      <NButton type="primary" secondary @click="apply">{{ tr("common.searchAction") }}</NButton>
      <span class="text-xs text-app-muted">{{ tr("common.total", { total }) }}</span>
    </div>
    <NCard :bordered="false">
      <NDataTable
        remote
        :columns="columns"
        :data="rows"
        :loading="loading"
        :row-key="(row: LoginLogRow) => row.id"
        :pagination="pagination"
        :scroll-x="900"
        @update:page="(value: number) => { page = value; load(); }"
        @update:page-size="(value: number) => { pageSize = value; page = 1; load(); }"
      />
    </NCard>
  </div>
</template>
