<script setup lang="ts">
import type { JobsSnapshot, JobSchedule } from "@forge/admin-core";
import { adminApi } from "../forge-client"
import { tr } from "../forge-store";
import { Pencil, Plus, RefreshCw, Rocket, Trash2 } from "lucide-vue-next";
import { computed, onMounted, reactive, ref } from "vue";
import { toast } from "vue-sonner";
import PageHeader from "../components/PageHeader.vue";
import UiBadge from "../components/ui/UiBadge.vue";
import UiButton from "../components/ui/UiButton.vue";
import UiCard from "../components/ui/UiCard.vue";
import UiDialog from "../components/ui/UiDialog.vue";
import UiInput from "../components/ui/UiInput.vue";
import UiSelect from "../components/ui/UiSelect.vue";
import UiSwitch from "../components/ui/UiSwitch.vue";
import UiTabs from "../components/ui/UiTabs.vue";
import UiTextarea from "../components/ui/UiTextarea.vue";
import { confirm } from "../lib/confirm";

const snapshot = ref<JobsSnapshot>({ definitions: [], schedules: [], recent: [], dead_letters: [] });
const loading = ref(true);
const tab = ref("schedules");
const enqueueOpen = ref(false);
const scheduleOpen = ref(false);
const editing = ref<JobSchedule | null>(null);
const enqueueJob = ref("");
const enqueuePayload = ref("{}");
const scheduleForm = reactive({ job: "", cron: "* * * * *", payload: "{}", enabled: true });

const tabs = computed(() => [
  { key: "schedules", label: tr("jobs.schedules") },
  { key: "definitions", label: tr("jobs.registered") },
  { key: "recent", label: tr("jobs.recent") },
  { key: "dead", label: tr("jobs.deadLetters") },
]);
const jobOptions = computed(() => snapshot.value.definitions.map((definition) => ({ value: definition.name, label: definition.name })));

async function load() {
  loading.value = true;
  try {
    const body = await adminApi.jobs();
    snapshot.value = body.data;
  } catch (error) {
    toast.error((error as Error).message);
  } finally {
    loading.value = false;
  }
}

function parsePayload(value: string): unknown | null {
  if (!value.trim()) return {};
  try {
    return JSON.parse(value);
  } catch {
    toast.error(tr("jobs.payloadInvalid"));
    return null;
  }
}

async function submitEnqueue() {
  if (!enqueueJob.value) return;
  const payload = parsePayload(enqueuePayload.value);
  if (payload === null) return;
  try {
    await adminApi.enqueueJob(enqueueJob.value, payload);
    toast.success(tr("jobs.enqueued"));
    enqueueOpen.value = false;
    await load();
  } catch (error) {
    toast.error((error as Error).message);
  }
}

function openSchedule(row?: JobSchedule) {
  editing.value = row ?? null;
  if (row) {
    scheduleForm.job = row.job;
    scheduleForm.cron = row.cron;
    scheduleForm.payload = JSON.stringify(row.payload ?? {});
    scheduleForm.enabled = row.enabled;
  } else {
    scheduleForm.job = "";
    scheduleForm.cron = "* * * * *";
    scheduleForm.payload = "{}";
    scheduleForm.enabled = true;
  }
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
    toast.success(tr("common.saved"));
    scheduleOpen.value = false;
    await load();
  } catch (error) {
    toast.error((error as Error).message);
  }
}

async function deleteSchedule(row: JobSchedule) {
  const ok = await confirm({ title: tr("common.confirmDelete"), danger: true });
  if (!ok) return;
  try {
    await adminApi.deleteSchedule(row.id);
    toast.success(tr("common.deleted"));
    await load();
  } catch (error) {
    toast.error((error as Error).message);
  }
}

async function requeue(id: string) {
  try {
    await adminApi.requeueDead(id);
    toast.success(tr("jobs.requeued"));
    await load();
  } catch (error) {
    toast.error((error as Error).message);
  }
}

async function discard(id: string) {
  const ok = await confirm({ title: tr("jobs.discardConfirm"), danger: true });
  if (!ok) return;
  try {
    await adminApi.discardDead(id);
    toast.success(tr("jobs.discarded"));
    await load();
  } catch (error) {
    toast.error((error as Error).message);
  }
}

onMounted(() => void load());
</script>

<template>
  <div class="space-y-4">
    <PageHeader :title="tr('jobs.title')">
      <template #actions>
        <UiButton variant="outline" size="sm" @click="load"><RefreshCw class="size-4" :class="loading && 'animate-spin'" /> {{ tr("common.refresh") }}</UiButton>
        <UiButton size="sm" @click="enqueueOpen = true"><Rocket class="size-4" /> {{ tr("jobs.enqueue") }}</UiButton>
      </template>
    </PageHeader>
    <UiTabs v-model="tab" :items="tabs" />

    <UiCard v-if="tab === 'schedules'" class="overflow-hidden">
      <div class="flex items-center justify-between border-b px-4 py-3">
        <span class="text-sm font-medium">{{ tr("jobs.schedules") }}</span>
        <UiButton size="sm" @click="openSchedule()"><Plus class="size-4" /> {{ tr("jobs.newSchedule") }}</UiButton>
      </div>
      <table class="w-full text-sm">
        <thead><tr class="border-b bg-muted/40"><th class="px-4 py-2 text-left text-xs text-muted-foreground">{{ tr("jobs.job") }}</th><th class="px-4 py-2 text-left text-xs text-muted-foreground">{{ tr("jobs.cron") }}</th><th class="px-4 py-2 text-left text-xs text-muted-foreground">{{ tr("jobs.enabled") }}</th><th class="px-4 py-2 text-left text-xs text-muted-foreground">{{ tr("jobs.payload") }}</th><th class="px-4 py-2 text-right text-xs text-muted-foreground">{{ tr("common.operations") }}</th></tr></thead>
        <tbody>
          <tr v-for="row in snapshot.schedules" :key="row.id" class="border-b hover:bg-muted/40">
            <td class="px-4 py-3 font-medium">{{ row.job }}</td>
            <td class="px-4 py-3"><code class="rounded bg-muted px-1.5 py-0.5 text-xs">{{ row.cron }}</code></td>
            <td class="px-4 py-3"><UiBadge :variant="row.enabled ? 'success' : 'secondary'">{{ row.enabled ? tr("common.enabled") : tr("common.disabled") }}</UiBadge></td>
            <td class="px-4 py-3"><code class="text-xs">{{ JSON.stringify(row.payload ?? {}) }}</code></td>
            <td class="px-4 py-3 text-right">
              <UiButton variant="ghost" size="icon" class="size-7" @click="openSchedule(row)"><Pencil class="size-3.5" /></UiButton>
              <UiButton variant="ghost" size="icon" class="size-7 text-destructive" @click="deleteSchedule(row)"><Trash2 class="size-3.5" /></UiButton>
            </td>
          </tr>
          <tr v-if="!snapshot.schedules.length"><td colspan="5" class="px-4 py-12 text-center text-sm text-muted-foreground">{{ tr("jobs.scheduleEmpty") }}</td></tr>
        </tbody>
      </table>
    </UiCard>

    <UiCard v-if="tab === 'definitions'" class="overflow-hidden">
      <table class="w-full text-sm">
        <thead><tr class="border-b bg-muted/40"><th class="px-4 py-2 text-left text-xs text-muted-foreground">{{ tr("common.name") }}</th><th class="px-4 py-2 text-left text-xs text-muted-foreground">{{ tr("jobs.permission") }}</th><th class="px-4 py-2 text-left text-xs text-muted-foreground">{{ tr("jobs.maxAttempts") }}</th><th class="px-4 py-2 text-left text-xs text-muted-foreground">{{ tr("jobs.retryable") }}</th></tr></thead>
        <tbody>
          <tr v-for="row in snapshot.definitions" :key="row.name" class="border-b">
            <td class="px-4 py-3 font-medium">{{ row.name }}</td>
            <td class="px-4 py-3">{{ row.permission ?? "-" }}</td>
            <td class="px-4 py-3">{{ row.max_attempts }}</td>
            <td class="px-4 py-3"><UiBadge :variant="row.retryable ? 'success' : 'secondary'">{{ row.retryable ? tr("common.yes") : tr("common.no") }}</UiBadge></td>
          </tr>
        </tbody>
      </table>
    </UiCard>

    <UiCard v-if="tab === 'recent'" class="overflow-hidden">
      <table class="w-full text-sm">
        <thead><tr class="border-b bg-muted/40"><th class="px-4 py-2 text-left text-xs text-muted-foreground">ID</th><th class="px-4 py-2 text-left text-xs text-muted-foreground">{{ tr("jobs.job") }}</th><th class="px-4 py-2 text-left text-xs text-muted-foreground">{{ tr("jobs.attempt") }}</th></tr></thead>
        <tbody>
          <tr v-for="row in snapshot.recent" :key="String(row.id ?? JSON.stringify(row))" class="border-b">
            <td class="px-4 py-3"><code class="text-xs">{{ row.id }}</code></td>
            <td class="px-4 py-3">{{ row.name }}</td>
            <td class="px-4 py-3">{{ row.attempt ?? "-" }}</td>
          </tr>
          <tr v-if="!snapshot.recent.length"><td colspan="3" class="px-4 py-12 text-center text-sm text-muted-foreground">{{ tr("common.noData") }}</td></tr>
        </tbody>
      </table>
    </UiCard>

    <UiCard v-if="tab === 'dead'" class="overflow-hidden">
      <table class="w-full text-sm">
        <thead><tr class="border-b bg-muted/40"><th class="px-4 py-2 text-left text-xs text-muted-foreground">ID</th><th class="px-4 py-2 text-left text-xs text-muted-foreground">{{ tr("jobs.job") }}</th><th class="px-4 py-2 text-left text-xs text-muted-foreground">{{ tr("common.message") }}</th><th class="px-4 py-2 text-right text-xs text-muted-foreground">{{ tr("common.operations") }}</th></tr></thead>
        <tbody>
          <tr v-for="row in snapshot.dead_letters" :key="row.envelope?.id ?? JSON.stringify(row)" class="border-b">
            <td class="px-4 py-3"><code class="text-xs">{{ row.envelope?.id }}</code></td>
            <td class="px-4 py-3">{{ row.envelope?.name }}</td>
            <td class="px-4 py-3 text-muted-foreground">{{ row.message }}</td>
            <td class="px-4 py-3 text-right">
              <template v-if="row.envelope?.id">
                <UiButton variant="ghost" size="sm" @click="requeue(row.envelope.id)">{{ tr("jobs.requeue") }}</UiButton>
                <UiButton variant="ghost" size="sm" class="text-destructive" @click="discard(row.envelope.id)">{{ tr("jobs.discard") }}</UiButton>
              </template>
            </td>
          </tr>
          <tr v-if="!snapshot.dead_letters.length"><td colspan="4" class="px-4 py-12 text-center text-sm text-muted-foreground">{{ tr("jobs.deadEmpty") }}</td></tr>
        </tbody>
      </table>
    </UiCard>

    <UiDialog v-model:open="enqueueOpen" :title="tr('jobs.enqueueTitle')">
      <div class="space-y-3">
        <div class="space-y-1.5">
          <label class="text-sm font-medium">{{ tr("jobs.job") }}</label>
          <UiSelect v-model="enqueueJob" :options="jobOptions" :placeholder="tr('jobs.selectJob')" />
        </div>
        <div class="space-y-1.5">
          <label class="text-sm font-medium">Payload JSON</label>
          <UiTextarea v-model="enqueuePayload" :rows="4" />
        </div>
      </div>
      <template #footer>
        <UiButton variant="outline" @click="enqueueOpen = false">{{ tr("common.cancel") }}</UiButton>
        <UiButton @click="submitEnqueue">{{ tr("jobs.enqueue") }}</UiButton>
      </template>
    </UiDialog>

    <UiDialog v-model:open="scheduleOpen" :title="editing ? tr('jobs.scheduleTitleEdit') : tr('jobs.scheduleTitleNew')">
      <div class="space-y-3">
        <div class="space-y-1.5">
          <label class="text-sm font-medium">{{ tr("jobs.job") }}</label>
          <UiSelect v-model="scheduleForm.job" :options="jobOptions" :placeholder="tr('jobs.selectJob')" />
        </div>
        <div class="space-y-1.5">
          <label class="text-sm font-medium">{{ tr("jobs.cronLabel") }}</label>
          <UiInput v-model="scheduleForm.cron" />
        </div>
        <div class="space-y-1.5">
          <label class="text-sm font-medium">Payload JSON</label>
          <UiTextarea v-model="scheduleForm.payload" :rows="3" />
        </div>
        <div class="flex items-center justify-between">
          <label class="text-sm font-medium">{{ tr("jobs.enabled") }}</label>
          <UiSwitch v-model="scheduleForm.enabled" />
        </div>
      </div>
      <template #footer>
        <UiButton variant="outline" @click="scheduleOpen = false">{{ tr("common.cancel") }}</UiButton>
        <UiButton @click="submitSchedule">{{ tr("common.save") }}</UiButton>
      </template>
    </UiDialog>
  </div>
</template>
