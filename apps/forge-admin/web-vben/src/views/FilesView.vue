<script setup lang="ts">
import { downloadBlob, fileToBase64, formatBytes, formatDateTime, type FileRow } from "@forge/admin-core";
import { adminApi } from "../forge-client"
import { store, tr } from "../forge-store";
import { Download, FolderOpen, RefreshCw, Trash2, Upload } from "lucide-vue-next";
import { onMounted, ref } from "vue";
import { toast } from "vue-sonner";
import PageHeader from "../components/PageHeader.vue";
import UiBadge from "../components/ui/UiBadge.vue";
import UiButton from "../components/ui/UiButton.vue";
import UiCard from "../components/ui/UiCard.vue";
import { confirm } from "../lib/confirm";

const rows = ref<FileRow[]>([]);
const loading = ref(true);
const uploading = ref(false);
const dragging = ref(false);
const fileInput = ref<HTMLInputElement | null>(null);

async function load() {
  loading.value = true;
  try {
    const body = await adminApi.files();
    rows.value = body.data ?? [];
  } catch (error) {
    toast.error((error as Error).message);
  } finally {
    loading.value = false;
  }
}

async function upload(file: File) {
  uploading.value = true;
  try {
    await adminApi.uploadFile(file.name, await fileToBase64(file));
    toast.success(tr("common.uploaded"));
    await load();
  } catch (error) {
    toast.error((error as Error).message);
  } finally {
    uploading.value = false;
  }
}

function onFileChange(event: Event) {
  const input = event.target as HTMLInputElement;
  const file = input.files?.[0];
  input.value = "";
  if (file) void upload(file);
}

function onDrop(event: DragEvent) {
  event.preventDefault();
  dragging.value = false;
  const file = event.dataTransfer?.files?.[0];
  if (file) void upload(file);
}

async function download(row: FileRow) {
  try {
    downloadBlob(await adminApi.downloadFile(row.id), row.name);
  } catch (error) {
    toast.error((error as Error).message);
  }
}

async function remove(row: FileRow) {
  const ok = await confirm({ title: tr("common.confirmDelete"), danger: true });
  if (!ok) return;
  try {
    await adminApi.deleteFile(row.id);
    toast.success(tr("common.deleted"));
    await load();
  } catch (error) {
    toast.error((error as Error).message);
  }
}

onMounted(() => void load());
</script>

<template>
  <div class="space-y-4">
    <PageHeader :title="tr('files.title')" :description="tr('files.uploadHint')">
      <template #actions>
        <UiButton variant="outline" size="sm" @click="load"><RefreshCw class="size-4" /> {{ tr("common.refresh") }}</UiButton>
      </template>
    </PageHeader>
    <div
      class="flex cursor-pointer flex-col items-center justify-center gap-2 rounded-xl border-2 border-dashed bg-card px-6 py-10 text-center transition-colors"
      :class="dragging ? 'border-primary bg-primary/5' : 'border-border hover:border-primary/50'"
      @click="fileInput?.click()"
      @dragover.prevent="dragging = true"
      @dragleave="dragging = false"
      @drop="onDrop"
    >
      <span class="flex size-10 items-center justify-center rounded-full bg-primary/10 text-primary">
        <RefreshCw v-if="uploading" class="size-5 animate-spin" />
        <Upload v-else class="size-5" />
      </span>
      <p class="text-sm font-medium">{{ tr("files.dropHint") }}</p>
      <p class="text-xs text-muted-foreground">{{ tr("files.uploadHint") }}</p>
      <input ref="fileInput" type="file" class="hidden" @change="onFileChange" />
    </div>
    <UiCard class="overflow-hidden">
      <table class="w-full text-sm">
        <thead>
          <tr class="border-b bg-muted/40">
            <th class="px-4 py-2 text-left text-xs text-muted-foreground">{{ tr("files.fileName") }}</th>
            <th class="px-4 py-2 text-left text-xs text-muted-foreground">{{ tr("files.size") }}</th>
            <th class="px-4 py-2 text-left text-xs text-muted-foreground">{{ tr("files.type") }}</th>
            <th class="px-4 py-2 text-left text-xs text-muted-foreground">{{ tr("files.uploader") }}</th>
            <th class="px-4 py-2 text-left text-xs text-muted-foreground">{{ tr("common.time") }}</th>
            <th class="px-4 py-2 text-right text-xs text-muted-foreground">{{ tr("common.operations") }}</th>
          </tr>
        </thead>
        <tbody>
          <tr v-if="loading"><td colspan="6" class="px-4 py-3"><div class="h-6 animate-pulse rounded bg-muted" /></td></tr>
          <tr v-for="row in rows" v-else :key="row.id" class="border-b hover:bg-muted/40">
            <td class="px-4 py-3 font-medium"><span class="flex items-center gap-2"><FolderOpen class="size-4 text-muted-foreground" />{{ row.name }}</span></td>
            <td class="px-4 py-3">{{ formatBytes(row.size) }}</td>
            <td class="px-4 py-3"><UiBadge variant="secondary">{{ row.content_type ?? "-" }}</UiBadge></td>
            <td class="px-4 py-3 text-muted-foreground">{{ row.uploaded_by ?? "-" }}</td>
            <td class="px-4 py-3 text-xs text-muted-foreground">{{ formatDateTime(row.created_at_unix, store.state.locale) }}</td>
            <td class="px-4 py-3 text-right">
              <UiButton variant="ghost" size="icon" class="size-7" @click="download(row)"><Download class="size-3.5" /></UiButton>
              <UiButton variant="ghost" size="icon" class="size-7 text-destructive" @click="remove(row)"><Trash2 class="size-3.5" /></UiButton>
            </td>
          </tr>
          <tr v-if="!loading && !rows.length"><td colspan="6" class="px-4 py-16 text-center text-sm text-muted-foreground">{{ tr("files.empty") }}</td></tr>
        </tbody>
      </table>
    </UiCard>
  </div>
</template>
