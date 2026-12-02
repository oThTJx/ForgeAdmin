<script setup lang="ts">
import { downloadBlob, fileToBase64, formatBytes, formatDateTime, type FileRow } from "@forge/admin-core";
import { adminApi } from "../forge-client"
import { store, tr } from "../forge-store";
import { Download, FolderOpen, RefreshCw, Trash2, Upload } from "lucide-vue-next";
import { NButton, NCard, NDataTable, NSpace, NTag, NUpload, useMessage, type DataTableColumns, type UploadCustomRequestOptions } from "naive-ui";
import { computed, h, onMounted, ref } from "vue";
import { useConfirmAction } from "../lib/confirm";

const message = useMessage();
const confirm = useConfirmAction();
const rows = ref<FileRow[]>([]);
const loading = ref(true);

async function load() {
  loading.value = true;
  try {
    const body = await adminApi.files();
    rows.value = body.data ?? [];
  } catch (error) {
    message.error((error as Error).message);
  } finally {
    loading.value = false;
  }
}

async function upload({ file, onFinish, onError }: UploadCustomRequestOptions) {
  if (!file.file) return;
  try {
    await adminApi.uploadFile(file.name, await fileToBase64(file.file));
    message.success(tr("common.uploaded"));
    onFinish();
    await load();
  } catch (error) {
    message.error((error as Error).message);
    onError();
  }
}

async function download(row: FileRow) {
  try {
    downloadBlob(await adminApi.downloadFile(row.id), row.name);
  } catch (error) {
    message.error((error as Error).message);
  }
}

async function remove(row: FileRow) {
  if (!(await confirm({ title: tr("common.confirmDelete"), danger: true }))) return;
  try {
    await adminApi.deleteFile(row.id);
    message.success(tr("common.deleted"));
    await load();
  } catch (error) {
    message.error((error as Error).message);
  }
}

const columns = computed<DataTableColumns<FileRow>>(() => [
  { title: tr("files.fileName"), key: "name", render: (row) => h("span", { class: "flex items-center gap-2 font-medium" }, [h(FolderOpen, { size: 16, class: "text-app-muted" }), row.name]) },
  { title: tr("files.size"), key: "size", width: 120, render: (row) => formatBytes(row.size) },
  { title: tr("files.type"), key: "content_type", width: 200, ellipsis: { tooltip: true }, render: (row) => h(NTag, { size: "small", bordered: false }, () => row.content_type ?? "-") },
  { title: tr("files.uploader"), key: "uploaded_by", width: 160, render: (row) => row.uploaded_by ?? "-" },
  { title: tr("common.time"), key: "created_at_unix", width: 190, render: (row) => h("span", { class: "text-xs" }, formatDateTime(row.created_at_unix, store.state.locale)) },
  {
    title: tr("common.operations"),
    key: "actions",
    width: 120,
    render: (row) =>
      h(NSpace, { justify: "end", size: 4 }, () => [
        h(NButton, { text: true, size: "tiny", onClick: () => download(row) }, { icon: () => h(Download, { size: 14 }), default: () => tr("files.download") }),
        h(NButton, { text: true, type: "error", size: "tiny", onClick: () => remove(row) }, { icon: () => h(Trash2, { size: 14 }), default: () => tr("common.delete") }),
      ]),
  },
]);

onMounted(() => void load());
</script>

<template>
  <div class="space-y-4">
    <div class="flex flex-wrap items-center justify-between gap-2">
      <div>
        <h1 class="text-xl font-semibold">{{ tr("files.title") }}</h1>
        <p class="mt-1 text-sm text-app-muted">{{ tr("files.uploadHint") }}</p>
      </div>
      <NButton size="small" @click="load"><template #icon><RefreshCw class="size-4" /></template>{{ tr("common.refresh") }}</NButton>
    </div>
    <NCard :bordered="false">
      <NUpload :custom-request="upload" :show-file-list="false" multiple>
        <div class="flex cursor-pointer flex-col items-center justify-center gap-2 rounded-xl border-2 border-dashed border-app-border bg-app-bg px-6 py-10 text-center transition-colors hover:border-brand/60">
          <span class="flex size-10 items-center justify-center rounded-full bg-brand/10 text-brand"><Upload class="size-5" /></span>
          <p class="text-sm font-medium">{{ tr("files.dropHint") }}</p>
          <p class="text-xs text-app-muted">{{ tr("files.uploadHint") }}</p>
        </div>
      </NUpload>
    </NCard>
    <NCard :bordered="false">
      <NDataTable :columns="columns" :data="rows" :loading="loading" :row-key="(row: FileRow) => row.id" :pagination="{ pageSize: 20 }" />
    </NCard>
  </div>
</template>
