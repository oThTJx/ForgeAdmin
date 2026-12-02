<script setup lang="ts">
import {
  columnLabel,
  downloadBlob,
  formColumns,
  hasPermission,
  loadListViews,
  resourcePermissionPrefix,
  saveListViews,
  type CrudResource,
  type SavedListView,
} from "@forge/admin-core";
import { store, tr } from "../forge-store"
import { createCrudController, type CrudRow } from "../forge-crud";
import {
  ChevronDown,
  ChevronRight,
  Columns3,
  Download,
  Eye,
  KeyRound,
  Loader2,
  Pencil,
  Plus,
  RefreshCw,
  RotateCcw,
  Search,
  Trash2,
  Upload,
} from "lucide-vue-next";
import { computed, onMounted, reactive, ref, watch } from "vue";
import { toast } from "vue-sonner";
import PageHeader from "../components/PageHeader.vue";
import CellValue from "../components/crud/CellValue.vue";
import FieldControl from "../components/crud/FieldControl.vue";
import UiBadge from "../components/ui/UiBadge.vue";
import UiButton from "../components/ui/UiButton.vue";
import UiCard from "../components/ui/UiCard.vue";
import UiDialog from "../components/ui/UiDialog.vue";
import UiDrawer from "../components/ui/UiDrawer.vue";
import UiInput from "../components/ui/UiInput.vue";
import UiPopover from "../components/ui/UiPopover.vue";
import UiSelect from "../components/ui/UiSelect.vue";
import { confirm } from "../lib/confirm";

type Row = CrudRow;
type Mode = "create" | "edit";

const props = withDefaults(
  defineProps<{
    resource: CrudResource;
    tree?: boolean;
    parentField?: string;
    description?: string;
  }>(),
  { tree: false, parentField: "parent_id", description: "" },
);

const controller = createCrudController(props.resource, {
  tree: props.tree,
  parentField: props.parentField,
});
const state = controller.state;
const columns = controller.columns;

const resourceName = computed(
  () => props.resource.listPath.replace(/^\/admin\//, "").split(/[/?]/)[0] ?? "",
);
const prefix = computed(() => resourcePermissionPrefix(resourceName.value));
const allowCreate = computed(() => hasPermission(store.permissions.value, prefix.value, "create"));
const allowEdit = computed(() => hasPermission(store.permissions.value, prefix.value, "update"));
const allowDelete = computed(() => hasPermission(store.permissions.value, prefix.value, "delete"));

const viewKey = computed(() => `${store.state.identity?.id ?? ""}:${props.resource.listPath}`);
const views = ref(loadListViews(viewKey.value, columns.value.map((column) => column.key)));
watch(viewKey, () => {
  views.value = loadListViews(viewKey.value, columns.value.map((column) => column.key));
});
const visibleColumns = computed(() =>
  columns.value.filter((column) => views.value.visible.includes(column.key)),
);

function persistViews(visible: string[], saved: SavedListView[] = views.value.views) {
  views.value = { visible, views: saved };
  saveListViews(viewKey.value, views.value);
}

function toggleColumn(key: string) {
  const checked = views.value.visible.includes(key);
  const next = checked
    ? views.value.visible.filter((item) => item !== key)
    : columns.value.map((column) => column.key).filter((item) => item === key || views.value.visible.includes(item));
  persistViews(next.length ? next : columns.value.map((column) => column.key));
}

const search = ref("");
function applyQuery() {
  void controller.applyQuery(search.value).catch((error: Error) => toast.error(error.message));
}
function resetQuery() {
  search.value = "";
  applyQuery();
}

const formOpen = ref(false);
const mode = ref<Mode>("create");
const editing = ref<Row | undefined>();
const values = reactive<Record<string, unknown>>({});
const errors = reactive<Record<string, string>>({});
const saving = ref(false);
const formFields = computed(() => formColumns(props.resource, mode.value));

function resetValues(seed?: Row) {
  for (const key of Object.keys(values)) delete values[key];
  for (const key of Object.keys(errors)) delete errors[key];
  Object.assign(values, props.resource.initialValues ?? {}, seed ?? {});
}

function openCreate(extra?: Row) {
  resetValues(extra);
  mode.value = "create";
  editing.value = undefined;
  formOpen.value = true;
}

function openEdit(row: Row) {
  const prepared = props.resource.prepareInitial ? props.resource.prepareInitial({ ...row }) : { ...row };
  resetValues(prepared);
  mode.value = "edit";
  editing.value = row;
  formOpen.value = true;
}

function validate() {
  for (const key of Object.keys(errors)) delete errors[key];
  for (const column of formFields.value) {
    const value = values[column.key];
    if (column.required && (value === undefined || value === null || value === "" || (Array.isArray(value) && !value.length))) {
      errors[column.key] = tr("common.required");
    }
    if (column.editor?.type === "password" && mode.value === "create" && value && String(value).length < 8) {
      errors[column.key] = tr("users.passwordRule");
    }
  }
  return Object.keys(errors).length === 0;
}

async function submit() {
  if (!validate()) return;
  saving.value = true;
  try {
    await controller.save(values, mode.value, editing.value);
    await controller.loadRelations();
    toast.success(tr("common.saved"));
    formOpen.value = false;
  } catch (error) {
    const code = (error as { code?: string }).code;
    if (code === "conflict" && props.resource.key === "system.users") toast.error(tr("users.usernameExists"));
    else toast.error((error as Error).message);
    if (code === "conflict") await controller.load();
  } finally {
    saving.value = false;
  }
}

const visibleIds = computed(() => state.rows.map((row) => String(row[props.resource.idField])));
const allSelected = computed(
  () => visibleIds.value.length > 0 && visibleIds.value.every((id) => state.selected.includes(id)),
);

function toggleAll(checked: boolean) {
  state.selected = checked ? [...new Set([...state.selected, ...visibleIds.value])] : [];
}

async function removeRow(row: Row) {
  const ok = await confirm({ title: tr("common.confirmDelete"), confirmText: tr("common.delete"), danger: true });
  if (!ok) return;
  try {
    await controller.deleteRow(row);
    toast.success(tr("common.deleted"));
  } catch (error) {
    toast.error((error as Error).message);
  }
}

async function batchDelete() {
  const ok = await confirm({
    title: tr("common.batchDeleteConfirm", { count: state.selected.length }),
    danger: true,
    confirmText: tr("common.delete"),
  });
  if (!ok) return;
  try {
    const result = await controller.batchDelete(state.selected);
    if (result.failed.length) {
      toast.warning(tr("common.batchDeletePartial", { deleted: result.deleted, failed: result.failed.length }));
    } else {
      toast.success(tr("common.batchDeleted", { count: result.deleted }));
    }
  } catch (error) {
    toast.error((error as Error).message);
  }
}

const recycleOpen = ref(false);
const recycleRows = ref<Row[]>([]);
const recycleLoading = ref(false);

async function openRecycle() {
  recycleOpen.value = true;
  recycleLoading.value = true;
  try {
    recycleRows.value = await controller.recycle();
  } catch (error) {
    toast.error((error as Error).message);
    recycleOpen.value = false;
  } finally {
    recycleLoading.value = false;
  }
}

async function restoreRow(row: Row) {
  try {
    await controller.restore(String(row[props.resource.idField]));
    toast.success(tr("common.restored"));
    recycleRows.value = await controller.recycle();
  } catch (error) {
    toast.error((error as Error).message);
  }
}

async function purgeRow(row: Row) {
  const ok = await confirm({ title: tr("common.purgeConfirm"), danger: true });
  if (!ok) return;
  try {
    await controller.purge(String(row[props.resource.idField]));
    toast.success(tr("common.purged"));
    recycleRows.value = await controller.recycle();
  } catch (error) {
    toast.error((error as Error).message);
  }
}

const passwordOpen = ref(false);
const passwordRow = ref<Row | null>(null);
const password = ref("");

function openPassword(row: Row) {
  passwordRow.value = row;
  password.value = "";
  passwordOpen.value = true;
}

async function savePassword() {
  if (!passwordRow.value) return;
  if (password.value.length < 8) {
    toast.error(tr("users.passwordRule"));
    return;
  }
  try {
    await controller.resetPassword(passwordRow.value, password.value);
    toast.success(tr("users.resetDone"));
    passwordOpen.value = false;
  } catch (error) {
    toast.error((error as Error).message);
  }
}

const fileRef = ref<HTMLInputElement | null>(null);
async function onImport(event: Event) {
  const input = event.target as HTMLInputElement;
  const file = input.files?.[0];
  input.value = "";
  if (!file) return;
  try {
    const result = await controller.importXlsx(file);
    if (result.failed.length) {
      toast.warning(
        tr("common.importPartial", {
          created: result.created,
          failed: result.failed.length,
          row: result.failed[0].row,
          error: result.failed[0].error,
        }),
      );
    } else {
      toast.success(tr("common.imported", { created: result.created }));
    }
  } catch (error) {
    toast.error((error as Error).message);
  }
}

async function exportXlsx() {
  try {
    downloadBlob(await controller.exportXlsx(), `${props.resource.key}.xlsx`);
  } catch (error) {
    toast.error((error as Error).message);
  }
}

const saveViewOpen = ref(false);
const viewName = ref("");

function saveView() {
  if (!viewName.value.trim()) return;
  const name = viewName.value.trim();
  const saved = [
    ...views.value.views.filter((view) => view.name !== name),
    { id: `${Date.now()}`, name, visible: views.value.visible },
  ];
  persistViews(views.value.visible, saved);
  saveViewOpen.value = false;
  toast.success(tr("listViews.saved"));
}

function applyView(view: SavedListView) {
  persistViews(view.visible.length ? view.visible : columns.value.map((column) => column.key));
}

const pageCount = computed(() => Math.max(1, Math.ceil(state.total / state.pageSize)));
const pageSizeOptions = computed(() =>
  [10, 20, 50, 100].map((size) => ({ value: size, label: `${size} ${tr("common.perPage")}` })),
);

onMounted(() => {
  void controller.load().catch((error: Error) => toast.error(error.message));
  void controller.loadRelations().catch(() => undefined);
});

function changePageSize(value: string | undefined) {
  if (value) void controller.setPageSize(Number(value));
}

function refresh() {
  void controller.load().catch((error: Error) => toast.error(error.message));
}

function toggleSort(field: string) {
  void controller.toggleSort(field).catch((error: Error) => toast.error(error.message));
}

function toggleExpanded(id: string) {
  void controller.toggleExpanded(id).catch((error: Error) => toast.error(error.message));
}
</script>

<template>
  <div class="space-y-4">
    <PageHeader :title="tr(props.resource.titleKey)" :description="props.description">
      <template #actions>
        <UiButton v-if="allowCreate" @click="openCreate()">
          <Plus class="size-4" /> {{ tr("common.create") }}
        </UiButton>
      </template>
    </PageHeader>

    <div class="flex flex-wrap items-center gap-2">
      <div class="relative">
        <Search class="absolute left-2.5 top-2.5 size-4 text-muted-foreground" />
        <UiInput v-model="search" class="w-56 pl-8" :placeholder="tr('common.searchPlaceholder')" @keydown.enter="applyQuery" />
      </div>
      <UiButton variant="secondary" @click="applyQuery">{{ tr("common.searchAction") }}</UiButton>
      <UiButton variant="ghost" @click="resetQuery">{{ tr("common.reset") }}</UiButton>
      <div class="mx-1 h-6 w-px bg-border" />
      <UiPopover class="w-52 p-2">
        <template #trigger>
          <UiButton variant="outline" size="sm"><Columns3 class="size-4" /> {{ tr("listViews.columns") }}</UiButton>
        </template>
        <div class="space-y-1">
          <label v-for="column in columns" :key="column.key" class="flex cursor-pointer items-center gap-2 rounded-md px-2 py-1.5 text-sm hover:bg-accent">
            <input
              type="checkbox"
              class="size-4 accent-primary"
              :checked="views.visible.includes(column.key)"
              :disabled="views.visible.length === 1 && views.visible.includes(column.key)"
              @change="toggleColumn(column.key)"
            />
            {{ columnLabel(column, tr) }}
          </label>
        </div>
      </UiPopover>
      <UiPopover class="w-48 p-2">
        <template #trigger>
          <UiButton variant="outline" size="sm"><Eye class="size-4" /> {{ tr("listViews.views") }}</UiButton>
        </template>
        <div class="space-y-1">
          <button
            v-for="view in views.views"
            :key="view.id"
            type="button"
            class="block w-full rounded-md px-2 py-1.5 text-left text-sm hover:bg-accent"
            @click="applyView(view)"
          >
            {{ view.name }}
          </button>
          <div v-if="views.views.length" class="my-1 h-px bg-border" />
          <button type="button" class="block w-full rounded-md px-2 py-1.5 text-left text-sm hover:bg-accent" @click="saveViewOpen = true">
            {{ tr("listViews.save") }}
          </button>
          <button type="button" class="block w-full rounded-md px-2 py-1.5 text-left text-sm hover:bg-accent" @click="persistViews(columns.map((column) => column.key))">
            {{ tr("listViews.reset") }}
          </button>
        </div>
      </UiPopover>
      <div class="ml-auto flex flex-wrap items-center gap-2">
        <UiButton variant="ghost" size="icon" @click="refresh">
          <RefreshCw class="size-4" :class="state.loading && 'animate-spin'" />
        </UiButton>
        <UiButton v-if="props.resource.capabilities.excel" variant="outline" size="sm" @click="exportXlsx">
          <Download class="size-4" /> {{ tr("common.exportXlsx") }}
        </UiButton>
        <template v-if="props.resource.capabilities.excel && allowCreate">
          <input ref="fileRef" type="file" accept=".xlsx" class="hidden" @change="onImport" />
          <UiButton variant="outline" size="sm" @click="fileRef?.click()">
            <Upload class="size-4" /> {{ tr("common.importXlsx") }}
          </UiButton>
        </template>
        <UiButton v-if="props.resource.capabilities.softDelete && allowDelete" variant="outline" size="sm" @click="openRecycle">
          <RotateCcw class="size-4" /> {{ tr("common.recycle") }}
        </UiButton>
        <UiButton v-if="props.resource.capabilities.batchDelete && allowDelete && state.selected.length" variant="destructive" size="sm" @click="batchDelete">
          <Trash2 class="size-4" /> {{ tr("common.batchDelete", { count: state.selected.length }) }}
        </UiButton>
      </div>
    </div>

    <UiCard class="overflow-hidden">
      <div class="w-full overflow-auto">
        <table class="w-full text-sm">
          <thead>
            <tr class="border-b bg-muted/40">
              <th v-if="props.resource.capabilities.batchDelete" class="w-10 px-3 py-2">
                <input type="checkbox" class="size-4 accent-primary" :checked="allSelected" @change="toggleAll(($event.target as HTMLInputElement).checked)" />
              </th>
              <th v-for="column in visibleColumns" :key="column.key" class="whitespace-nowrap px-4 py-2 text-left text-xs font-medium uppercase tracking-wide text-muted-foreground">
                <button type="button" class="inline-flex items-center gap-1" @click="!props.tree && toggleSort(column.key)">
                  {{ columnLabel(column, tr) }}
                  <ChevronDown
                    v-if="!props.tree"
                    class="size-3 transition-transform"
                    :class="state.sort?.field === column.key ? (state.sort.desc ? 'rotate-180' : '') : 'opacity-30'"
                  />
                </button>
              </th>
              <th class="w-40 px-4 py-2 text-right text-xs font-medium uppercase tracking-wide text-muted-foreground">
                {{ tr("common.operations") }}
              </th>
            </tr>
          </thead>
          <tbody>
            <template v-if="state.loading">
              <tr v-for="index in 4" :key="`skeleton-${index}`" class="border-b">
                <td :colspan="visibleColumns.length + 2" class="px-4 py-3"><div class="h-6 animate-pulse rounded bg-muted" /></td>
              </tr>
            </template>
            <template v-else-if="state.rows.length">
              <tr v-for="row in state.rows" :key="String(row[props.resource.idField])" class="border-b transition-colors hover:bg-muted/40">
                <td v-if="props.resource.capabilities.batchDelete" class="px-3 py-3">
                  <input
                    type="checkbox"
                    class="size-4 accent-primary"
                    :checked="state.selected.includes(String(row[props.resource.idField]))"
                    @change="controller.toggleSelected(String(row[props.resource.idField]))"
                  />
                </td>
                <td v-for="(column, index) in visibleColumns" :key="column.key" class="max-w-[320px] truncate px-4 py-3">
                  <span v-if="index === 0 && props.tree" class="flex items-center gap-1" :style="{ paddingLeft: `${(row.__depth ?? 0) * 16}px` }">
                    <button v-if="row.__hasChildren" type="button" class="rounded p-0.5 hover:bg-accent" @click="toggleExpanded(String(row[props.resource.idField]))">
                      <ChevronDown v-if="state.expanded.has(String(row[props.resource.idField]))" class="size-3.5" />
                      <ChevronRight v-else class="size-3.5" />
                    </button>
                    <span v-else class="w-4" />
                    <CellValue :column="column" :row="row" :relations="state.relations[column.key]" :locale="store.state.locale" />
                  </span>
                  <CellValue v-else :column="column" :row="row" :relations="state.relations[column.key]" :locale="store.state.locale" />
                </td>
                <td class="px-4 py-3 text-right">
                  <div class="flex justify-end gap-1">
                    <UiButton v-if="props.tree && allowCreate" variant="ghost" size="icon" class="size-7" :title="tr('menus.addChild')" @click="openCreate({ [props.parentField]: row[props.resource.idField] })">
                      <Plus class="size-3.5" />
                    </UiButton>
                    <UiButton v-if="allowEdit" variant="ghost" size="icon" class="size-7" :title="tr('common.edit')" @click="openEdit(row)">
                      <Pencil class="size-3.5" />
                    </UiButton>
                    <UiButton v-if="props.resource.resetPasswordPath && allowEdit" variant="ghost" size="icon" class="size-7" :title="tr('users.resetPassword')" @click="openPassword(row)">
                      <KeyRound class="size-3.5" />
                    </UiButton>
                    <UiButton v-if="allowDelete" variant="ghost" size="icon" class="size-7 text-destructive" :title="tr('common.delete')" @click="removeRow(row)">
                      <Trash2 class="size-3.5" />
                    </UiButton>
                  </div>
                </td>
              </tr>
            </template>
            <tr v-else>
              <td :colspan="visibleColumns.length + 2" class="px-4 py-16 text-center text-sm text-muted-foreground">{{ tr("common.noData") }}</td>
            </tr>
          </tbody>
        </table>
      </div>
      <div v-if="!props.tree" class="flex flex-wrap items-center justify-between gap-2 border-t px-4 py-3 text-xs text-muted-foreground">
        <span>{{ tr("common.total", { total: state.total }) }}</span>
        <div class="flex items-center gap-2">
          <UiSelect class="w-32" :model-value="String(state.pageSize)" :options="pageSizeOptions" @update:model-value="changePageSize" />
          <UiButton variant="outline" size="sm" :disabled="state.page <= 1" @click="controller.setPage(state.page - 1)">‹</UiButton>
          <span>{{ state.page }} / {{ pageCount }}</span>
          <UiButton variant="outline" size="sm" :disabled="state.page >= pageCount" @click="controller.setPage(state.page + 1)">›</UiButton>
        </div>
      </div>
    </UiCard>

    <UiDrawer
      v-model:open="formOpen"
      :title="`${mode === 'edit' ? tr('common.edit') : tr('common.create')} · ${tr(props.resource.titleKey)}`"
    >
      <div class="grid gap-4 sm:grid-cols-2">
        <div
          v-for="column in formFields"
          :key="column.key"
          class="space-y-1.5"
          :class="(column.editor?.type === 'menuTree' || column.editor?.type === 'textarea') && 'sm:col-span-2'"
        >
          <label class="text-sm font-medium">
            {{ columnLabel(column, tr) }}
            <span v-if="column.required" class="text-destructive">*</span>
          </label>
          <FieldControl v-model="values[column.key]" :column="column" />
          <p v-if="errors[column.key]" class="text-xs text-destructive">{{ errors[column.key] }}</p>
        </div>
      </div>
      <template #footer>
        <UiButton variant="outline" @click="formOpen = false">{{ tr("common.cancel") }}</UiButton>
        <UiButton :disabled="saving" @click="submit">
          <Loader2 v-if="saving" class="size-4 animate-spin" />
          {{ tr("common.save") }}
        </UiButton>
      </template>
    </UiDrawer>

    <UiDialog v-model:open="passwordOpen" :title="tr('users.resetTitle', { name: String(passwordRow?.username ?? '') })" :description="tr('users.resetHint')">
      <div class="space-y-1.5">
        <label class="text-sm font-medium">{{ tr("auth.newPassword") }}</label>
        <UiInput v-model="password" type="password" />
      </div>
      <template #footer>
        <UiButton variant="outline" @click="passwordOpen = false">{{ tr("common.cancel") }}</UiButton>
        <UiButton @click="savePassword">{{ tr("users.resetPassword") }}</UiButton>
      </template>
    </UiDialog>

    <UiDialog v-model:open="recycleOpen" :title="tr('common.recycle')" class="max-w-3xl">
      <div class="max-h-[60vh] overflow-auto">
        <table class="w-full text-sm">
          <thead>
            <tr class="border-b bg-muted/40">
              <th v-for="column in columns.slice(0, 4)" :key="column.key" class="px-3 py-2 text-left text-xs text-muted-foreground">
                {{ columnLabel(column, tr) }}
              </th>
              <th class="px-3 py-2 text-right text-xs text-muted-foreground">{{ tr("common.operations") }}</th>
            </tr>
          </thead>
          <tbody>
            <tr v-if="recycleLoading"><td :colspan="5" class="px-3 py-3"><div class="h-6 animate-pulse rounded bg-muted" /></td></tr>
            <tr v-for="row in recycleRows" v-else :key="String(row[props.resource.idField])" class="border-b">
              <td v-for="column in columns.slice(0, 4)" :key="column.key" class="px-3 py-2">
                <CellValue :column="column" :row="row" :relations="state.relations[column.key]" :locale="store.state.locale" />
              </td>
              <td class="px-3 py-2 text-right">
                <UiButton variant="ghost" size="sm" @click="restoreRow(row)">{{ tr("common.restore") }}</UiButton>
                <UiButton variant="ghost" size="sm" class="text-destructive" @click="purgeRow(row)">{{ tr("common.purge") }}</UiButton>
              </td>
            </tr>
            <tr v-if="!recycleLoading && !recycleRows.length">
              <td :colspan="5" class="px-3 py-12 text-center text-sm text-muted-foreground">{{ tr("common.recycleEmpty") }}</td>
            </tr>
          </tbody>
        </table>
      </div>
    </UiDialog>

    <UiDialog v-model:open="saveViewOpen" :title="tr('listViews.saveTitle')" class="max-w-sm">
      <UiInput v-model="viewName" :placeholder="tr('listViews.namePlaceholder')" />
      <template #footer>
        <UiButton variant="outline" @click="saveViewOpen = false">{{ tr("common.cancel") }}</UiButton>
        <UiButton @click="saveView">{{ tr("common.save") }}</UiButton>
      </template>
    </UiDialog>

    <div v-if="state.selected.length" class="fixed bottom-4 left-1/2 z-20 -translate-x-1/2">
      <UiBadge variant="secondary">{{ tr("common.selected", { count: state.selected.length }) }}</UiBadge>
    </div>
  </div>
</template>
