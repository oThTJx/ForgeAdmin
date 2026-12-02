<script setup lang="ts">
import { formatDateTime, type SessionRow } from "@forge/admin-core";
import { adminApi } from "../forge-client"
import { store, tr } from "../forge-store";
import { RefreshCw } from "lucide-vue-next";
import { NButton, NCard, NDataTable, NSpace, NTag, useMessage, type DataTableColumns } from "naive-ui";
import { computed, h, onMounted, ref } from "vue";
import { useConfirmAction } from "../lib/confirm";

const message = useMessage();
const confirm = useConfirmAction();
const rows = ref<SessionRow[]>([]);
const loading = ref(true);

async function load() {
  loading.value = true;
  try {
    const body = await adminApi.sessions();
    rows.value = body.data ?? [];
  } catch (error) {
    message.error((error as Error).message);
  } finally {
    loading.value = false;
  }
}

async function kick(id: string) {
  if (!(await confirm({ title: `${tr("sessions.kick")}?`, danger: true }))) return;
  try {
    await adminApi.kickSession(id);
    message.success(tr("common.kicked"));
    await load();
  } catch (error) {
    message.error((error as Error).message);
  }
}

const columns = computed<DataTableColumns<SessionRow>>(() => [
  { title: tr("sessions.session"), key: "id", render: (row) => h("code", { class: "text-xs" }, `${row.id.slice(0, 8)}…`) },
  { title: tr("sessions.user"), key: "user_id" },
  { title: tr("sessions.entry"), key: "entry_id", render: (row) => (row.entry_id ? h(NTag, { size: "small", bordered: false }, () => row.entry_id) : "-") },
  { title: "perm_version", key: "perm_version", width: 120 },
  { title: tr("sessions.created"), key: "created_at_unix", render: (row) => h("span", { class: "text-xs" }, formatDateTime(row.created_at_unix, store.state.locale)) },
  { title: tr("sessions.expires"), key: "expires_at_unix", render: (row) => h("span", { class: "text-xs" }, formatDateTime(row.expires_at_unix, store.state.locale)) },
  {
    title: tr("common.operations"),
    key: "actions",
    width: 140,
    render: (row) =>
      h(NSpace, { justify: "end" }, () => [
        h(NButton, { text: true, type: "error", size: "tiny", onClick: () => kick(row.id) }, () => tr("sessions.kick")),
      ]),
  },
]);

onMounted(() => void load());
</script>

<template>
  <div class="space-y-4">
    <div class="flex items-center justify-between">
      <h1 class="text-xl font-semibold">{{ tr("sessions.title") }}</h1>
      <NButton size="small" @click="load"><template #icon><RefreshCw class="size-4" /></template>{{ tr("common.refresh") }}</NButton>
    </div>
    <NCard :bordered="false">
      <NDataTable :columns="columns" :data="rows" :loading="loading" :row-key="(row: SessionRow) => row.id" :pagination="false" :scroll-x="900" />
    </NCard>
  </div>
</template>
