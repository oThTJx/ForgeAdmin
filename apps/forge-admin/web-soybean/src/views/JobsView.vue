<script setup lang="ts">
import type { JobsSnapshot, JobSchedule } from "@forge/admin-core";
import { adminApi } from "../forge-client"
import { tr } from "../forge-store";
import { Plus, RefreshCw, Rocket } from "lucide-vue-next";
import {
  NButton,
  NCard,
  NDataTable,
  NInput,
  NModal,
  NSelect,
  NSpace,
  NSwitch,
  NTag,
  useMessage,
  type DataTableColumns,
} from "naive-ui";
import { computed, h, onMounted, reactive, ref } from "vue";
import { useConfirmAction } from "../lib/confirm";

const message = useMessage();
const confirm = useConfirmAction();
const snapshot = ref<JobsSnapshot>({ definitions: [], schedules: [], recent: [], dead_letters: [] });
const loading = ref(true);
const tab = ref("schedules");
const enqueueOpen = ref(false);
const scheduleOpen = ref(false);
const editing = ref<JobSchedule | null>(null);
const enqueueJob = ref<string | null>(null);
const enqueuePayload = ref("{}");
const scheduleForm = reactive({ job: null as string | null, cron: "* * * * *", payload: "{}", enabled: true });

async function load() {
  loading.value = true;
  try {
    const body = await adminApi.jobs();
    snapshot.value = body.data;
  } catch (error) {
    message.error((error as Error).message);
  } finally {
    loading.value = false;
  }
}

const jobOptions = computed(() => snapshot.value.definitions.map((definition) => ({ label: definition.name, value: definition.name })));

function parsePayload(value: string): unknown | null {
  if (!value.trim()) return {};
  try {
    return JSON.parse(value);
  } catch {
    message.error(tr("jobs.payloadInvalid"));
    return null;
  }
}

async function submitEnqueue() {
  if (!enqueueJob.value) return;
  const payload = parsePayload(enqueuePayload.value);
  if (payload === null) return;
  try {
    await adminApi.enqueueJob(enqueueJob.value, payload);
    message.success(tr("jobs.enqueued"));
    enqueueOpen.value = false;
    await load();
  } catch (error) {
    message.error((error as Error).message);
  }
}

function openSchedule(row?: JobSchedule) {
  editing.value = row ?? null;
  scheduleForm.job = row?.job ?? null;
  scheduleForm.cron = row?.cron ?? "* * * * *";
  scheduleForm.payload = JSON.stringify(row?.payload ?? {});
  scheduleForm.enabled = row?.enabled ?? true;
  scheduleOpen.value = true;
}

async function submitSchedule() {
  if (!scheduleForm.job || !scheduleForm.cron) return;
  const payload = parsePayload(scheduleForm.payload);
  if (payload === null) return;
  const body = { job: scheduleForm.job, cron: scheduleForm.cron, payload, enabled: scheduleForm.enabled };
  try {
    if (editing.value) await adminApi.updateSchedule(editing.value.id, body);
    else await adminApi.createSchedule(body);
    message.success(tr("common.saved"));
    scheduleOpen.value = false;
    await load();
  } catch (error) {
    message.error((error as Error).message);
  }
}

async function deleteSchedule(row: JobSchedule) {
  if (!(await confirm({ title: tr("common.confirmDelete"), danger: true }))) return;
  try {
    await adminApi.deleteSchedule(row.id);
    message.success(tr("common.deleted"));
    await load();
  } catch (error) {
    message.error((error as Error).message);
  }
}

async function requeue(id: string) {
  try {
    await adminApi.requeueDead(id);
    message.success(tr("jobs.requeued"));
    await load();
  } catch (error) {
    message.error((error as Error).message);
  }
}

async function discard(id: string) {
  if (!(await confirm({ title: tr("jobs.discardConfirm"), danger: true }))) return;
  try {
    await adminApi.discardDead(id);
    message.success(tr("jobs.discarded"));
    await load();
  } catch (error) {
    message.error((error as Error).message);
  }
}

const actionButtons = (row: JobSchedule) =>
  h(NSpace, { justify: "end", size: 4 }, () => [
    h(NButton, { text: true, type: "primary", size: "tiny", onClick: () => openSchedule(row) }, () => tr("common.edit")),
    h(NButton, { text: true, type: "error", size: "tiny", onClick: () => deleteSchedule(row) }, () => tr("common.delete")),
  ]);

const scheduleColumns = computed<DataTableColumns<JobSchedule>>(() => [
  { title: tr("jobs.job"), key: "job" },
  { title: tr("jobs.cron"), key: "cron", render: (row) => h("code", { class: "rounded bg-app-bg px-1.5 py-0.5 text-xs" }, row.cron) },
  { title: tr("jobs.enabled"), key: "enabled", width: 100, render: (row) => h(NTag, { size: "small", type: row.enabled ? "success" : "default", bordered: false }, () => (row.enabled ? tr("common.enabled") : tr("common.disabled"))) },
  { title: tr("jobs.payload"), key: "payload", render: (row) => h("code", { class: "text-xs" }, JSON.stringify(row.payload ?? {})) },
  { title: tr("common.operations"), key: "actions", width: 140, render: (row) => actionButtons(row) },
]);

const definitionColumns = computed<DataTableColumns<JobsSnapshot["definitions"][number]>>(() => [
  { title: tr("common.name"), key: "name" },
  { title: tr("jobs.permission"), key: "permission", render: (row) => row.permission ?? "-" },
  { title: tr("jobs.maxAttempts"), key: "max_attempts", width: 140 },
  { title: tr("jobs.retryable"), key: "retryable", width: 120, render: (row) => h(NTag, { size: "small", type: row.retryable ? "success" : "default", bordered: false }, () => (row.retryable ? tr("common.yes") : tr("common.no"))) },
]);

const recentColumns = computed<DataTableColumns<JobsSnapshot["recent"][number]>>(() => [
  { title: "ID", key: "id", render: (row) => h("code", { class: "text-xs" }, row.id) },
  { title: tr("jobs.job"), key: "name" },
  { title: tr("jobs.attempt"), key: "attempt", width: 120 },
]);

const deadColumns = computed<DataTableColumns<JobsSnapshot["dead_letters"][number]>>(() => [
  { title: "ID", key: "id", render: (row) => h("code", { class: "text-xs" }, row.envelope?.id ?? "-") },
  { title: tr("jobs.job"), key: "name", render: (row) => row.envelope?.name ?? "-" },
  { title: tr("common.message"), key: "message", ellipsis: { tooltip: true } },
  {
    title: tr("common.operations"),
    key: "actions",
    width: 180,
    render: (row) =>
      row.envelope?.id
        ? h(NSpace, { justify: "end", size: 4 }, () => [
            h(NButton, { text: true, type: "primary", size: "tiny", onClick: () => requeue(row.envelope!.id!) }, () => tr("jobs.requeue")),
            h(NButton, { text: true, type: "error", size: "tiny", onClick: () => discard(row.envelope!.id!) }, () => tr("jobs.discard")),
          ])
        : null,
  },
]);

onMounted(() => void load());
</script>

<template>
  <div class="space-y-4">
    <div class="flex flex-wrap items-center justify-between gap-2">
      <h1 class="text-xl font-semibold">{{ tr("jobs.title") }}</h1>
      <div class="flex gap-2">
        <NButton size="small" @click="load"><template #icon><RefreshCw class="size-4" :class="loading && 'animate-spin'" /></template>{{ tr("common.refresh") }}</NButton>
        <NButton size="small" type="primary" @click="enqueueOpen = true"><template #icon><Rocket class="size-4" /></template>{{ tr("jobs.enqueue") }}</NButton>
      </div>
    </div>
    <NSpace>
      <NButton :type="tab === 'schedules' ? 'primary' : 'default'" size="small" @click="tab = 'schedules'">{{ tr("jobs.schedules") }}</NButton>
      <NButton :type="tab === 'definitions' ? 'primary' : 'default'" size="small" @click="tab = 'definitions'">{{ tr("jobs.registered") }}</NButton>
      <NButton :type="tab === 'recent' ? 'primary' : 'default'" size="small" @click="tab = 'recent'">{{ tr("jobs.recent") }}</NButton>
      <NButton :type="tab === 'dead' ? 'primary' : 'default'" size="small" @click="tab = 'dead'">{{ tr("jobs.deadLetters") }}</NButton>
    </NSpace>

    <NCard v-if="tab === 'schedules'" :bordered="false">
      <template #header>
        <div class="flex items-center justify-between"><span class="font-semibold">{{ tr("jobs.schedules") }}</span><NButton size="small" type="primary" @click="openSchedule()"><template #icon><Plus class="size-4" /></template>{{ tr("jobs.newSchedule") }}</NButton></div>
      </template>
      <NDataTable :columns="scheduleColumns" :data="snapshot.schedules" :loading="loading" :row-key="(row: JobSchedule) => row.id" :pagination="false" />
    </NCard>
    <NCard v-if="tab === 'definitions'" :bordered="false">
      <NDataTable :columns="definitionColumns" :data="snapshot.definitions" :row-key="(row: JobsSnapshot['definitions'][number]) => row.name" :pagination="false" />
    </NCard>
    <NCard v-if="tab === 'recent'" :bordered="false">
      <NDataTable :columns="recentColumns" :data="snapshot.recent" :row-key="(row: JobsSnapshot['recent'][number]) => String(row.id ?? JSON.stringify(row))" :pagination="{ pageSize: 10 }" />
    </NCard>
    <NCard v-if="tab === 'dead'" :bordered="false">
      <NDataTable :columns="deadColumns" :data="snapshot.dead_letters" :row-key="(row: JobsSnapshot['dead_letters'][number]) => row.envelope?.id ?? JSON.stringify(row)" :pagination="false" />
    </NCard>

    <NModal v-model:show="enqueueOpen" preset="card" class="max-w-lg" :title="tr('jobs.enqueueTitle')" :bordered="false">
      <div class="space-y-3">
        <div><p class="mb-1 text-sm font-medium">{{ tr("jobs.job") }}</p><NSelect v-model:value="enqueueJob" :options="jobOptions" :placeholder="tr('jobs.selectJob')" /></div>
        <div><p class="mb-1 text-sm font-medium">Payload JSON</p><NInput v-model:value="enqueuePayload" type="textarea" :rows="4" /></div>
      </div>
      <template #footer>
        <NSpace justify="end">
          <NButton @click="enqueueOpen = false">{{ tr("common.cancel") }}</NButton>
          <NButton type="primary" @click="submitEnqueue">{{ tr("jobs.enqueue") }}</NButton>
        </NSpace>
      </template>
    </NModal>

    <NModal v-model:show="scheduleOpen" preset="card" class="max-w-lg" :title="editing ? tr('jobs.scheduleTitleEdit') : tr('jobs.scheduleTitleNew')" :bordered="false">
      <div class="space-y-3">
        <div><p class="mb-1 text-sm font-medium">{{ tr("jobs.job") }}</p><NSelect v-model:value="scheduleForm.job" :options="jobOptions" :placeholder="tr('jobs.selectJob')" /></div>
        <div><p class="mb-1 text-sm font-medium">{{ tr("jobs.cronLabel") }}</p><NInput v-model:value="scheduleForm.cron" /></div>
        <div><p class="mb-1 text-sm font-medium">Payload JSON</p><NInput v-model:value="scheduleForm.payload" type="textarea" :rows="3" /></div>
        <div class="flex items-center justify-between"><span class="text-sm font-medium">{{ tr("jobs.enabled") }}</span><NSwitch v-model:value="scheduleForm.enabled" /></div>
      </div>
      <template #footer>
        <NSpace justify="end">
          <NButton @click="scheduleOpen = false">{{ tr("common.cancel") }}</NButton>
          <NButton type="primary" @click="submitSchedule">{{ tr("common.save") }}</NButton>
        </NSpace>
      </template>
    </NModal>
  </div>
</template>
