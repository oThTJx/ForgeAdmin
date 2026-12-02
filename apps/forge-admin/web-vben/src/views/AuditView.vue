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
import { ChevronDown, ChevronRight, Download, RefreshCw, Search } from "lucide-vue-next";
import { onMounted, ref } from "vue";
import { toast } from "vue-sonner";
import PageHeader from "../components/PageHeader.vue";
import UiBadge from "../components/ui/UiBadge.vue";
import UiButton from "../components/ui/UiButton.vue";
import UiCard from "../components/ui/UiCard.vue";
import UiInput from "../components/ui/UiInput.vue";

const rows = ref<AuditRow[]>([]);
const loading = ref(true);
const resource = ref("");
const action = ref("");
const actor = ref("");
const expanded = ref<string | null>(null);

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
    toast.error((error as Error).message);
  } finally {
    loading.value = false;
  }
}

function exportCsv() {
  downloadText(auditRowsToCsv(rows.value), "audit.csv", "text/csv;charset=utf-8");
  toast.success(tr("common.saved"));
}

function exportJson() {
  downloadText(JSON.stringify(rows.value, null, 2), "audit.json", "application/json;charset=utf-8");
  toast.success(tr("common.saved"));
}

onMounted(() => void load());
</script>

<template>
  <div class="space-y-4">
    <PageHeader :title="tr('audit.title')" :description="tr('audit.limitReached', { count: 500 })">
      <template #actions>
        <UiButton variant="outline" size="sm" @click="load"><RefreshCw class="size-4" /> {{ tr("common.refresh") }}</UiButton>
        <UiButton variant="outline" size="sm" @click="exportCsv"><Download class="size-4" /> {{ tr("audit.exportCsv") }}</UiButton>
        <UiButton variant="outline" size="sm" @click="exportJson"><Download class="size-4" /> {{ tr("audit.exportJson") }}</UiButton>
      </template>
    </PageHeader>
    <UiCard class="p-4">
      <div class="flex flex-wrap items-end gap-3">
        <div class="space-y-1"><p class="text-xs text-muted-foreground">{{ tr("audit.resource") }}</p><UiInput v-model="resource" class="w-44" placeholder="orders / users" /></div>
        <div class="space-y-1"><p class="text-xs text-muted-foreground">{{ tr("audit.action") }}</p><UiInput v-model="action" class="w-44" placeholder="create / update" /></div>
        <div class="space-y-1"><p class="text-xs text-muted-foreground">{{ tr("audit.actor") }}</p><UiInput v-model="actor" class="w-44" /></div>
        <UiButton @click="load"><Search class="size-4" /> {{ tr("common.searchAction") }}</UiButton>
      </div>
    </UiCard>
    <UiCard class="overflow-hidden">
      <table class="w-full text-sm">
        <thead>
          <tr class="border-b bg-muted/40">
            <th class="w-8 px-3 py-2" />
            <th class="px-4 py-2 text-left text-xs text-muted-foreground">{{ tr("common.time") }}</th>
            <th class="px-4 py-2 text-left text-xs text-muted-foreground">{{ tr("audit.resource") }}</th>
            <th class="px-4 py-2 text-left text-xs text-muted-foreground">{{ tr("audit.action") }}</th>
            <th class="px-4 py-2 text-left text-xs text-muted-foreground">{{ tr("audit.record") }}</th>
            <th class="px-4 py-2 text-left text-xs text-muted-foreground">{{ tr("audit.actor") }}</th>
          </tr>
        </thead>
        <tbody>
          <tr v-if="loading"><td colspan="6" class="px-4 py-3"><div class="h-6 animate-pulse rounded bg-muted" /></td></tr>
          <template v-for="row in rows" v-else :key="row.id">
            <tr class="border-b hover:bg-muted/40">
              <td class="px-3 py-2">
                <button type="button" class="rounded p-1 hover:bg-accent" @click="expanded = expanded === row.id ? null : row.id">
                  <ChevronDown v-if="expanded === row.id" class="size-3.5" />
                  <ChevronRight v-else class="size-3.5" />
                </button>
              </td>
              <td class="px-4 py-2 text-xs text-muted-foreground">{{ formatDateTime(row.at, store.state.locale) }}</td>
              <td class="px-4 py-2"><UiBadge>{{ row.resource_id }}</UiBadge></td>
              <td class="px-4 py-2"><UiBadge variant="secondary">{{ row.action }}</UiBadge></td>
              <td class="px-4 py-2"><code class="text-xs">{{ row.record_id ?? "-" }}</code></td>
              <td class="px-4 py-2 text-xs text-muted-foreground">{{ row.actor_user_id ?? "-" }}</td>
            </tr>
            <tr v-if="expanded === row.id" class="border-b bg-muted/30">
              <td colspan="6" class="px-6 py-3">
                <pre class="max-h-64 overflow-auto rounded-lg bg-muted p-3 text-xs">{{ JSON.stringify({ before: row.before, after: row.after }, null, 2) }}</pre>
              </td>
            </tr>
          </template>
          <tr v-if="!loading && !rows.length"><td colspan="6" class="px-4 py-16 text-center text-sm text-muted-foreground">{{ tr("common.noData") }}</td></tr>
        </tbody>
      </table>
    </UiCard>
  </div>
</template>
