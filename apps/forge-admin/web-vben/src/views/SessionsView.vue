<script setup lang="ts">
import { formatDateTime, type SessionRow } from "@forge/admin-core";
import { adminApi } from "../forge-client"
import { store, tr } from "../forge-store";
import { LogOut, RefreshCw } from "lucide-vue-next";
import { onMounted, ref } from "vue";
import { toast } from "vue-sonner";
import PageHeader from "../components/PageHeader.vue";
import UiBadge from "../components/ui/UiBadge.vue";
import UiButton from "../components/ui/UiButton.vue";
import UiCard from "../components/ui/UiCard.vue";
import { confirm } from "../lib/confirm";

const rows = ref<SessionRow[]>([]);
const loading = ref(true);

async function load() {
  loading.value = true;
  try {
    const body = await adminApi.sessions();
    rows.value = body.data ?? [];
  } catch (error) {
    toast.error((error as Error).message);
  } finally {
    loading.value = false;
  }
}

async function kick(id: string) {
  const ok = await confirm({ title: `${tr("sessions.kick")}?`, danger: true });
  if (!ok) return;
  try {
    await adminApi.kickSession(id);
    toast.success(tr("common.kicked"));
    await load();
  } catch (error) {
    toast.error((error as Error).message);
  }
}

onMounted(() => void load());
</script>

<template>
  <div class="space-y-4">
    <PageHeader :title="tr('sessions.title')">
      <template #actions>
        <UiButton variant="outline" size="sm" @click="load"><RefreshCw class="size-4" /> {{ tr("common.refresh") }}</UiButton>
      </template>
    </PageHeader>
    <UiCard class="overflow-hidden">
      <table class="w-full text-sm">
        <thead>
          <tr class="border-b bg-muted/40">
            <th class="px-4 py-2 text-left text-xs text-muted-foreground">{{ tr("sessions.session") }}</th>
            <th class="px-4 py-2 text-left text-xs text-muted-foreground">{{ tr("sessions.user") }}</th>
            <th class="px-4 py-2 text-left text-xs text-muted-foreground">{{ tr("sessions.entry") }}</th>
            <th class="px-4 py-2 text-left text-xs text-muted-foreground">perm_version</th>
            <th class="px-4 py-2 text-left text-xs text-muted-foreground">{{ tr("sessions.created") }}</th>
            <th class="px-4 py-2 text-left text-xs text-muted-foreground">{{ tr("sessions.expires") }}</th>
            <th class="px-4 py-2 text-right text-xs text-muted-foreground">{{ tr("common.operations") }}</th>
          </tr>
        </thead>
        <tbody>
          <tr v-if="loading"><td colspan="7" class="px-4 py-3"><div class="h-6 animate-pulse rounded bg-muted" /></td></tr>
          <tr v-for="row in rows" v-else :key="row.id" class="border-b hover:bg-muted/40">
            <td class="px-4 py-3"><code class="text-xs" :title="row.id">{{ row.id.slice(0, 8) }}…</code></td>
            <td class="px-4 py-3">{{ row.user_id }}</td>
            <td class="px-4 py-3"><UiBadge v-if="row.entry_id" variant="secondary">{{ row.entry_id }}</UiBadge><span v-else>-</span></td>
            <td class="px-4 py-3">{{ row.perm_version ?? "-" }}</td>
            <td class="px-4 py-3 text-xs text-muted-foreground">{{ formatDateTime(row.created_at_unix, store.state.locale) }}</td>
            <td class="px-4 py-3 text-xs text-muted-foreground">{{ formatDateTime(row.expires_at_unix, store.state.locale) }}</td>
            <td class="px-4 py-3 text-right">
              <UiButton variant="ghost" size="sm" class="text-destructive" @click="kick(row.id)"><LogOut class="size-3.5" /> {{ tr("sessions.kick") }}</UiButton>
            </td>
          </tr>
          <tr v-if="!loading && !rows.length"><td colspan="7" class="px-4 py-16 text-center text-sm text-muted-foreground">{{ tr("common.noData") }}</td></tr>
        </tbody>
      </table>
    </UiCard>
  </div>
</template>
