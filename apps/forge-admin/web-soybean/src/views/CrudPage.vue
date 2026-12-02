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
  Pencil,
  Plus,
  RefreshCw,
  RotateCcw,
  Search,
  Trash2,
  Upload,
} from "lucide-vue-next";
import {
  NButton,
  NCheckbox,
  NDataTable,
  NDrawer,
  NDrawerContent,
  NDropdown,
  NForm,
  NFormItem,
  NInput,
  NModal,
  NPopover,
  NSpace,
  NTag,
  NText,
  useDialog,
  useMessage,
  type DataTableColumns,
  type DataTableRowKey,
} from "naive-ui";
import { computed, h, onMounted, reactive, ref, watch, type VNode } from "vue";
import CrudField from "./CrudField.vue";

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

const message = useMessage();
const dialog = useDialog();
const controller = createCrudController(props.resource, { tree: props.tree, parentField: props.parentField });
const state = controller.state;
const columns = controller.columns;

const resourceName = computed(() => props.resource.listPath.replace(/^\/admin\//, "").split(/[/?]/)[0] ?? "");
const prefix = computed(() => resourcePermissionPrefix(resourceName.value));
const allowCreate = computed(() => hasPermission(store.permissions.value, prefix.value, "create"));
const allowEdit = computed(() => hasPermission(store.permissions.value, prefix.value, "update"));
const allowDelete = computed(() => hasPermission(store.permissions.value, prefix.value, "delete"));

const viewKey = computed(() => `${store.state.identity?.id ?? ""}:${props.resource.listPath}`);
const views = ref(loadListViews(viewKey.value, columns.value.map((column) => column.key)));
watch(viewKey, () => {
  views.value = loadListViews(viewKey.value, columns.value.map((column) => column.key));
});
const visibleColumns = computed(() => columns.value.filter((column) => views.value.visible.includes(column.key)));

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

function confirmAction(options: { title: string; content?: string; positive?: string; danger?: boolean }): Promise<boolean> {
  return new Promise((resolve) => {
    let settled = false;
    const done = (value: boolean) => {
      if (settled) return;
      settled = true;
      resolve(value);
    };
    dialog.warning({
      title: options.title,
      content: options.content,
      positiveText: options.positive ?? tr("common.confirm"),
      negativeText: tr("common.cancel"),
      positiveButtonProps: options.danger ? { type: "error" } : undefined,
      onPositiveClick: () => done(true),
      onNegativeClick: () => done(false),
      onMaskClick: () => done(false),
      onClose: () => done(false),
    });
  });
}

const search = ref("");
function applyQuery() {
  void controller.applyQuery(search.value).catch((error: Error) => message.error(error.message));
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
  resetValues(props.resource.prepareInitial ? props.resource.prepareInitial({ ...row }) : { ...row });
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
    message.success(tr("common.saved"));
    formOpen.value = false;
  } catch (error) {
    const code = (error as { code?: string }).code;
    if (code === "conflict" && props.resource.key === "system.users") message.error(tr("users.usernameExists"));
    else message.error((error as Error).message);
    if (code === "conflict") await controller.load();
  } finally {
    saving.value = false;
  }
}

async function removeRow(row: Row) {
  if (!(await confirmAction({ title: tr("common.confirmDelete"), positive: tr("common.delete"), danger: true }))) return;
  try {
    await controller.deleteRow(row);
    message.success(tr("common.deleted"));
  } catch (error) {
    message.error((error as Error).message);
  }
}

async function batchDelete() {
  if (
    !(await confirmAction({
      title: tr("common.batchDeleteConfirm", { count: state.selected.length }),
      positive: tr("common.delete"),
      danger: true,
    }))
  )
    return;
  try {
    const result = await controller.batchDelete(state.selected);
    if (result.failed.length) {
      message.warning(tr("common.batchDeletePartial", { deleted: result.deleted, failed: result.failed.length }));
    } else {
      message.success(tr("common.batchDeleted", { count: result.deleted }));
    }
  } catch (error) {
    message.error((error as Error).message);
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
    message.error((error as Error).message);
    recycleOpen.value = false;
  } finally {
    recycleLoading.value = false;
  }
}

async function restoreRow(row: Row) {
  try {
    await controller.restore(String(row[props.resource.idField]));
    message.success(tr("common.restored"));
    recycleRows.value = await controller.recycle();
  } catch (error) {
    message.error((error as Error).message);
  }
}

async function purgeRow(row: Row) {
  if (!(await confirmAction({ title: tr("common.purgeConfirm"), danger: true }))) return;
  try {
    await controller.purge(String(row[props.resource.idField]));
    message.success(tr("common.purged"));
    recycleRows.value = await controller.recycle();
  } catch (error) {
    message.error((error as Error).message);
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
    message.error(tr("users.passwordRule"));
    return;
  }
  try {
    await controller.resetPassword(passwordRow.value, password.value);
    message.success(tr("users.resetDone"));
    passwordOpen.value = false;
  } catch (error) {
    message.error((error as Error).message);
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
      message.warning(
        tr("common.importPartial", {
          created: result.created,
          failed: result.failed.length,
          row: result.failed[0].row,
          error: result.failed[0].error,
        }),
      );
    } else {
      message.success(tr("common.imported", { created: result.created }));
    }
  } catch (error) {
    message.error((error as Error).message);
  }
}

async function exportXlsx() {
  try {
    downloadBlob(await controller.exportXlsx(), `${props.resource.key}.xlsx`);
  } catch (error) {
    message.error((error as Error).message);
  }
}

const saveViewOpen = ref(false);
const viewName = ref("");
function saveView() {
  if (!viewName.value.trim()) return;
  const name = viewName.value.trim();
  persistViews(views.value.visible, [
    ...views.value.views.filter((view) => view.name !== name),
    { id: `${Date.now()}`, name, visible: views.value.visible },
  ]);
  saveViewOpen.value = false;
  message.success(tr("listViews.saved"));
}

const viewOptions = computed(() => [
  ...views.value.views.map((view) => ({ label: view.name, key: `view:${view.id}` })),
  { type: "divider" as const, key: "divider" },
  { label: tr("listViews.save"), key: "save" },
  { label: tr("listViews.reset"), key: "reset" },
]);

function onViewSelect(key: string) {
  if (key === "save") {
    viewName.value = "";
    saveViewOpen.value = true;
    return;
  }
  if (key === "reset") {
    persistViews(columns.value.map((column) => column.key));
    return;
  }
  if (key.startsWith("view:")) {
    const view = views.value.views.find((item) => item.id === key.slice(5));
    if (view) persistViews(view.visible.length ? view.visible : columns.value.map((column) => column.key));
  }
}

function statusType(value: unknown): "success" | "error" | "warning" | "default" | "info" {
  if (value === "active" || value === "menu") return "success";
  if (value === "disabled" || value === "button") return "error";
  if (value === "dir") return "warning";
  return "default";
}

function statusLabel(column: (typeof columns.value)[number], value: unknown): string {
  const editor = column.editor;
  if (editor && (editor.type === "select" || editor.type === "tags")) {
    const option = (editor.options ?? []).find((item) => String(item.value) === String(value));
    if (option) return option.labelKey ? tr(option.labelKey) : (option.label ?? String(option.value));
  }
  if (value === "active") return tr("common.enabled");
  if (value === "disabled") return tr("common.disabled");
  if (value === "menu") return tr("menus.menu");
  if (value === "dir") return tr("menus.dir");
  if (value === "button") return tr("menus.button");
  return String(value);
}

function cell(column: (typeof columns.value)[number], row: Row): VNode {
  const value = column.display ? column.display(row) : row[column.key];
  if (value === null || value === undefined || value === "") return h(NText, { depth: 3 }, () => "-");
  const format = column.format;
  if (format === "status") return h(NTag, { type: statusType(value), size: "small", bordered: false }, () => statusLabel(column, value));
  if (format === "boolean") return h(NTag, { type: value ? "success" : "default", size: "small", bordered: false }, () => (value ? tr("common.yes") : tr("common.no")));
  if (format === "password") return h("span", "••••••••");
  if (format === "number") return h("span", new Intl.NumberFormat(store.state.locale).format(Number(value)));
  if (format === "datetime") return h("span", new Intl.DateTimeFormat(store.state.locale).format(new Date(value as string)));
  if (format === "unix") {
    const date = Number(value);
    return h("span", date ? new Intl.DateTimeFormat(store.state.locale).format(new Date(date * 1000)) : "-");
  }
  if (format === "bytes") {
    const bytes = Number(value);
    const units = ["B", "KB", "MB", "GB", "TB"];
    const index = bytes > 0 ? Math.min(4, Math.floor(Math.log(bytes) / Math.log(1024))) : 0;
    return h("span", `${(bytes / 1024 ** index).toFixed(index ? 1 : 0)} ${units[index]}`);
  }
  if (format === "json") return h("code", { class: "text-xs" }, JSON.stringify(value));
  if (format === "tags" || format === "array") {
    const list = Array.isArray(value) ? value : [value];
    return h(NSpace, { size: 4, wrap: true }, () =>
      list.map((item) =>
        h(NTag, { size: "small", bordered: false }, () => state.relations[column.key]?.get(String(item)) ?? String(item)),
      ),
    );
  }
  const relation = state.relations[column.key]?.get(String(value));
  return h("span", relation ?? (Array.isArray(value) ? value.join(", ") : String(value)));
}

const dataColumns = computed<DataTableColumns<Row>>(() => {
  const list: DataTableColumns<Row> = [];
  if (props.resource.capabilities.batchDelete) list.push({ type: "selection" });
  visibleColumns.value.forEach((column, index) => {
    list.push({
      title: columnLabel(column, tr),
      key: column.key,
      width: column.width,
      ellipsis: { tooltip: true },
      sorter: props.tree ? false : "default",
      render: (row) => {
        const content = cell(column, row);
        if (props.tree && index === 0) {
          const id = String(row[props.resource.idField]);
          return h("span", { class: "flex items-center gap-1", style: { paddingLeft: `${Number(row.__depth ?? 0) * 16}px` } }, [
            row.__hasChildren
              ? h(
                  NButton,
                  { text: true, size: "tiny", onClick: () => controller.toggleExpanded(id) },
                  { icon: () => h(state.expanded.has(id) ? ChevronDown : ChevronRight, { size: 14 }) },
                )
              : h("span", { class: "w-4" }, ""),
            content,
          ]);
        }
        return content;
      },
    });
  });
  list.push({
    title: tr("common.operations"),
    key: "__actions",
    fixed: "right",
    width: props.tree ? 150 : 140,
    render: (row) => {
      const buttons: VNode[] = [];
      const action = (
        icon: typeof Plus,
        onClick: () => void,
        type: "default" | "primary" | "error" = "default",
        title = "",
      ) => h(NButton, { quaternary: true, circle: true, size: "tiny", type, title, onClick }, { icon: () => h(icon, { size: 15 }) });
      if (props.tree && allowCreate.value) {
        buttons.push(action(Plus, () => openCreate({ [props.parentField]: row[props.resource.idField] }), "primary", tr("menus.addChild")));
      }
      if (allowEdit.value) {
        buttons.push(action(Pencil, () => openEdit(row), "primary", tr("common.edit")));
      }
      if (props.resource.resetPasswordPath && allowEdit.value) {
        buttons.push(action(KeyRound, () => openPassword(row), "default", tr("users.resetPassword")));
      }
      if (allowDelete.value) {
        buttons.push(action(Trash2, () => void removeRow(row), "error", tr("common.delete")));
      }
      return h(NSpace, { size: 2, justify: "end", wrap: false }, () => buttons);
    },
  });
  return list;
});

const pagination = computed(() =>
  props.tree
    ? false
    : {
        page: state.page,
        pageSize: state.pageSize,
        itemCount: state.total,
        showSizePicker: true,
        pageSizes: [10, 20, 50, 100],
      },
);

function onSorterChange(sorter: { columnKey?: string | number; order?: "ascend" | "descend" } | null) {
  if (!sorter || !sorter.order) void controller.setSort(null);
  else void controller.setSort(String(sorter.columnKey), sorter.order === "descend");
}

const checkedKeys = computed<DataTableRowKey[]>(() => state.selected);

const recycleColumns = computed<DataTableColumns<Row>>(() => [
  ...columns.value.slice(0, 4).map((column) => ({
    title: columnLabel(column, tr),
    key: column.key,
    render: (row: Row) => cell(column, row),
  })),
  {
    title: tr("common.operations"),
    key: "__actions",
    render: (row: Row) =>
      h(NSpace, { justify: "end" }, () => [
        h(NButton, { text: true, size: "tiny", onClick: () => restoreRow(row) }, () => tr("common.restore")),
        h(NButton, { text: true, type: "error", size: "tiny", onClick: () => purgeRow(row) }, () => tr("common.purge")),
      ]),
  },
]);

onMounted(() => {
  void controller.load().catch((error: Error) => message.error(error.message));
  void controller.loadRelations().catch(() => undefined);
});
</script>

<template>
  <div class="space-y-4">
    <div class="flex flex-wrap items-end justify-between gap-3">
      <div>
        <h1 class="text-xl font-semibold tracking-tight">{{ tr(props.resource.titleKey) }}</h1>
        <p v-if="props.description" class="mt-1 text-sm text-app-muted">{{ props.description }}</p>
      </div>
      <NButton v-if="allowCreate" type="primary" @click="openCreate()">
        <template #icon><Plus class="size-4" /></template>
        {{ tr("common.create") }}
      </NButton>
    </div>

    <div class="flex flex-wrap items-center gap-2">
      <div class="relative">
        <Search class="absolute left-2.5 top-2.5 size-4 text-app-muted" />
        <NInput v-model:value="search" class="w-56 pl-8" :placeholder="tr('common.searchPlaceholder')" @keydown.enter="applyQuery" />
      </div>
      <NButton secondary @click="applyQuery">{{ tr("common.searchAction") }}</NButton>
      <NButton quaternary @click="resetQuery">{{ tr("common.reset") }}</NButton>
      <NPopover trigger="click">
        <template #trigger>
          <NButton size="small"><template #icon><Columns3 class="size-4" /></template>{{ tr("listViews.columns") }}</NButton>
        </template>
        <div class="space-y-1">
          <NCheckbox
            v-for="column in columns"
            :key="column.key"
            :checked="views.visible.includes(column.key)"
            :disabled="views.visible.length === 1 && views.visible.includes(column.key)"
            @update:checked="toggleColumn(column.key)"
          >
            {{ columnLabel(column, tr) }}
          </NCheckbox>
        </div>
      </NPopover>
      <NDropdown :options="viewOptions" @select="onViewSelect">
        <NButton size="small"><template #icon><Eye class="size-4" /></template>{{ tr("listViews.views") }}</NButton>
      </NDropdown>
      <div class="ml-auto flex flex-wrap items-center gap-2">
        <NButton quaternary circle @click="controller.load()"><template #icon><RefreshCw class="size-4" :class="state.loading && 'animate-spin'" /></template></NButton>
        <NButton v-if="props.resource.capabilities.excel" size="small" @click="exportXlsx">
          <template #icon><Download class="size-4" /></template>{{ tr("common.exportXlsx") }}
        </NButton>
        <template v-if="props.resource.capabilities.excel && allowCreate">
          <input ref="fileRef" type="file" accept=".xlsx" class="hidden" @change="onImport" />
          <NButton size="small" @click="fileRef?.click()">
            <template #icon><Upload class="size-4" /></template>{{ tr("common.importXlsx") }}
          </NButton>
        </template>
        <NButton v-if="props.resource.capabilities.softDelete && allowDelete" size="small" @click="openRecycle">
          <template #icon><RotateCcw class="size-4" /></template>{{ tr("common.recycle") }}
        </NButton>
        <NButton v-if="props.resource.capabilities.batchDelete && allowDelete && state.selected.length" type="error" size="small" @click="batchDelete">
          {{ tr("common.batchDelete", { count: state.selected.length }) }}
        </NButton>
      </div>
    </div>
    <p class="text-xs text-app-muted">{{ tr("common.total", { total: state.total }) }}</p>

    <div class="overflow-hidden rounded-2xl border border-app-border bg-app-card">
      <NDataTable
        :columns="dataColumns"
        :data="state.rows"
        :loading="state.loading"
        :row-key="(row: Row) => String(row[props.resource.idField])"
        :pagination="pagination"
        :checked-row-keys="checkedKeys"
        :remote="!props.tree"
        :scroll-x="1200"
        @update:checked-row-keys="(keys: DataTableRowKey[]) => (state.selected = keys.map(String))"
        @update:page="(page: number) => controller.setPage(page)"
        @update:page-size="(size: number) => controller.setPageSize(size)"
        @update:sorter="onSorterChange"
      />
    </div>

    <NDrawer v-model:show="formOpen" :width="560" placement="right">
      <NDrawerContent :title="`${mode === 'edit' ? tr('common.edit') : tr('common.create')} · ${tr(props.resource.titleKey)}`" closable>
        <NForm label-placement="top">
          <NFormItem
            v-for="column in formFields"
            :key="column.key"
            :label="columnLabel(column, tr)"
            :validation-status="errors[column.key] ? 'error' : undefined"
            :feedback="errors[column.key]"
          >
            <CrudField v-model="values[column.key]" :column="column" />
          </NFormItem>
        </NForm>
        <template #footer>
          <NSpace justify="end">
            <NButton @click="formOpen = false">{{ tr("common.cancel") }}</NButton>
            <NButton type="primary" :loading="saving" @click="submit">{{ tr("common.save") }}</NButton>
          </NSpace>
        </template>
      </NDrawerContent>
    </NDrawer>

    <NModal v-model:show="passwordOpen" preset="card" class="max-w-md" :title="tr('users.resetTitle', { name: String(passwordRow?.username ?? '') })" :bordered="false">
      <p class="mb-3 text-sm text-app-muted">{{ tr("users.resetHint") }}</p>
      <NInput v-model:value="password" type="password" show-password-on="click" :placeholder="tr('auth.newPassword')" />
      <template #footer>
        <NSpace justify="end">
          <NButton @click="passwordOpen = false">{{ tr("common.cancel") }}</NButton>
          <NButton type="primary" @click="savePassword">{{ tr("users.resetPassword") }}</NButton>
        </NSpace>
      </template>
    </NModal>

    <NModal v-model:show="recycleOpen" preset="card" style="width: 820px" :title="tr('common.recycle')" :bordered="false">
      <NDataTable
        size="small"
        :loading="recycleLoading"
        :data="recycleRows"
        :columns="recycleColumns"
        :row-key="(row: Row) => String(row[props.resource.idField])"
        :pagination="false"
      />
    </NModal>

    <NModal v-model:show="saveViewOpen" preset="card" class="max-w-sm" :title="tr('listViews.saveTitle')" :bordered="false">
      <NInput v-model:value="viewName" :placeholder="tr('listViews.namePlaceholder')" />
      <template #footer>
        <NSpace justify="end">
          <NButton @click="saveViewOpen = false">{{ tr("common.cancel") }}</NButton>
          <NButton type="primary" @click="saveView">{{ tr("common.save") }}</NButton>
        </NSpace>
      </template>
    </NModal>
  </div>
</template>
