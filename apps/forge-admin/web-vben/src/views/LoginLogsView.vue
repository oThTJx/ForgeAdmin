<script setup lang="ts">
import { formatDateTime, type LoginLogRow } from "@forge/admin-core";
import { adminApi } from "../forge-client"
import { store, tr } from "../forge-store";
import { RefreshCw, Search } from "lucide-vue-next";
import { computed, onMounted, ref, watch } from "vue";
import { toast } from "vue-sonner";
import PageHeader from "../components/PageHeader.vue";
import UiBadge from "../components/ui/UiBadge.vue";
import UiButton from "../components/ui/UiButton.vue";
import UiCard from "../components/ui/UiCard.vue";
import UiInput from "../components/ui/UiInput.vue";

const rows = ref<LoginLogRow[]>([]);
const total = ref(0);
const loading = ref(true);
const q = ref("");
const applied = ref("");
const page = ref(1);
const pageSize = 20;
const pageCount = computed(() => Math.max(1, Math.ceil(total.value / pageSize)));

async function load() {
  loading.value = true;
  try {
    const body = await adminApi.loginLogs({
      start: (page.value - 1) * pageSize,
      limit: pageSize,
      q: applied.value || undefined,
    });
    rows.value = body.data ?? [];
    total.value = body.total ?? 0;
  } catch (error) {
    toast.error((error as Error).message);
  } finally {
    loading.value = false;
  }
}

function apply() {
  applied.value = q.value;
  page.value = 1;
  void load();
}

watch(page, () => void load());
onMounted(() => void load());
</script>

<template>
  <div class="space-y-4">
    <PageHeader :title="tr('loginLogs.title')">
      <template #actions>
        <UiButton variant="outline" size="sm" @click="load"><RefreshCw class="size-4" /> {{ tr("common.refresh") }}</UiButton>
      </template>
    </PageHeader>
    <div class="flex items-center gap-2">
      <div class="relative">
        <Search class="absolute left-2.5 top-2.5 size-4 text-muted-foreground" />
        <UiInput v-model="q" class="w-56 pl-8" :placeholder="tr('common.searchPlaceholder')" @keydown.enter="apply" />
      </div>
      <UiButton variant="secondary" @click="apply">{{ tr("common.searchAction") }}</UiButton>
    </div>
    <UiCard class="overflow-hidden">
      <table class="w-full text-sm">
        <thead>
          <tr class="border-b bg-muted/40">
            <th class="px-4 py-2 text-left text-xs text-muted-foreground">{{ tr("loginLogs.username") }}</th>
            <th class="px-4 py-2 text-left text-xs text-muted-foreground">{{ tr("loginLogs.result") }}</th>
            <th class="px-4 py-2 text-left text-xs text-muted-foreground">{{ tr("common.message") }}</th>
            <th class="px-4 py-2 text-left text-xs text-muted-foreground">{{ tr("loginLogs.entry") }}</th>
            <th class="px-4 py-2 text-left text-xs text-muted-foreground">{{ tr("common.time") }}</th>
          </tr>
        </thead>
        <tbody>
          <tr v-if="loading"><td colspan="5" class="px-4 py-3"><div class="h-6 animate-pulse rounded bg-muted" /></td></tr>
          <tr v-for="row in rows" v-else :key="row.id" class="border-b hover:bg-muted/40">
            <td class="px-4 py-3 font-medium">{{ row.username }}</td>
            <td class="px-4 py-3"><UiBadge :variant="row.success ? 'success' : 'destructive'">{{ row.success ? tr("loginLogs.success") : tr("loginLogs.failed") }}</UiBadge></td>
            <td class="max-w-[320px] truncate px-4 py-3 text-muted-foreground">{{ row.message ?? "-" }}</td>
            <td class="px-4 py-3"><UiBadge v-if="row.entry" variant="secondary">{{ row.entry }}</UiBadge><span v-else>-</span></td>
            <td class="px-4 py-3 text-xs text-muted-foreground">{{ formatDateTime(row.at_unix, store.state.locale) }}</td>
          </tr>
          <tr v-if="!loading && !rows.length"><td colspan="5" class="px-4 py-16 text-center text-sm text-muted-foreground">{{ tr("common.noData") }}</td></tr>
        </tbody>
      </table>
      <div class="flex items-center justify-between border-t px-4 py-3 text-xs text-muted-foreground">
        <span>{{ tr("common.total", { total }) }}</span>
        <div class="flex items-center gap-2">
          <UiButton variant="outline" size="sm" :disabled="page <= 1" @click="page -= 1">‹</UiButton>
          <span>{{ page }} / {{ pageCount }}</span>
          <UiButton variant="outline" size="sm" :disabled="page >= pageCount" @click="page += 1">›</UiButton>
        </div>
      </div>
    </UiCard>
  </div>
</template>
