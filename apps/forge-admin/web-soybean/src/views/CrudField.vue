<script setup lang="ts">
import type { ColumnDef, SelectOption } from "@forge/admin-core";
import { client } from "../forge-client"
import { store, tr } from "../forge-store"
import { loadOptions } from "../forge-options";
import { NInput, NInputNumber, NSelect, NSwitch, NTree, type TreeOption } from "naive-ui";
import { computed, onMounted, ref, watch } from "vue";

const props = defineProps<{ column: ColumnDef }>();
const model = defineModel<unknown>();

const editor = computed(() => props.column.editor ?? { type: "text" as const });
const options = ref<SelectOption[]>([]);
const codes = ref<Array<{ label: string; value: string }>>([]);
const menuTree = ref<TreeOption[]>([]);

const textValue = computed({
  get: () => (model.value as string) ?? "",
  set: (value: string) => (model.value = value),
});
const numberValue = computed({
  get: () => (typeof model.value === "number" ? model.value : null),
  set: (value: number | null) => (model.value = value ?? undefined),
});
const switchValue = computed({
  get: () => Boolean(model.value),
  set: (value: boolean) => (model.value = value),
});
const singleValue = computed({
  get: () => (model.value === undefined || model.value === null || model.value === "" ? null : String(model.value)),
  set: (value: string | null) => (model.value = value ?? undefined),
});
const multiValue = computed({
  get: () => (Array.isArray(model.value) ? model.value.map(String) : []),
  set: (value: string[]) => (model.value = value),
});

type MenuRow = {
  id: string;
  parent_id?: string | null;
  title: string;
  title_i18n?: Record<string, string> | null;
  sort?: number;
};

function buildTree(rows: MenuRow[]): TreeOption[] {
  const byParent = new Map<string | null, MenuRow[]>();
  for (const row of rows) {
    const key = row.parent_id ?? null;
    const list = byParent.get(key) ?? [];
    list.push(row);
    byParent.set(key, list);
  }
  const walk = (parent: string | null): TreeOption[] =>
    (byParent.get(parent) ?? [])
      .sort((a, b) => Number(a.sort ?? 0) - Number(b.sort ?? 0))
      .map((row) => ({
        key: row.id,
        label: row.title_i18n?.[store.state.locale] ?? row.title,
        children: walk(row.id),
      }));
  return walk(null);
}

async function loadData() {
  const current = editor.value;
  if (current.type === "select" || current.type === "tags") {
    options.value = current.options ?? [];
    return;
  }
  if (current.type === "asyncSelect") {
    options.value = await loadOptions(current).catch(() => []);
    return;
  }
  if (current.type === "permissionCodes") {
    try {
      const body = await client.get<{ data: string[] }>("/admin/permission-codes");
      codes.value = (body.data ?? []).map((code) => ({ label: code, value: code }));
    } catch {
      codes.value = [];
    }
    return;
  }
  if (current.type === "menuTree") {
    try {
      const body = await client.get<{ data: MenuRow[] }>("/admin/menus?_limit=200");
      menuTree.value = buildTree(body.data ?? []);
    } catch {
      menuTree.value = [];
    }
  }
}

onMounted(() => void loadData());
watch(editor, () => void loadData());

function toOptions(list: SelectOption[]) {
  return list.map((option) => ({
    label: option.labelKey ? tr(option.labelKey) : (option.label ?? String(option.value)),
    value: String(option.value),
  }));
}
</script>

<template>
  <NInput v-if="editor.type === 'password'" v-model:value="textValue" type="password" show-password-on="click" :placeholder="tr('users.passwordRule')" />
  <NInput v-else-if="editor.type === 'textarea'" v-model:value="textValue" type="textarea" :rows="editor.rows ?? 3" />
  <NInputNumber v-else-if="editor.type === 'number'" v-model:value="numberValue" class="w-full" />
  <NSwitch v-else-if="editor.type === 'switch'" v-model:value="switchValue" />
  <NSelect
    v-else-if="editor.type === 'select'"
    v-model:value="singleValue"
    :options="toOptions(options)"
    clearable
    :placeholder="tr('common.select')"
  />
  <NSelect
    v-else-if="editor.type === 'asyncSelect' && !editor.multiple"
    v-model:value="singleValue"
    :options="toOptions(options)"
    filterable
    clearable
    :placeholder="tr('common.select')"
  />
  <NSelect
    v-else-if="(editor.type === 'asyncSelect' && editor.multiple) || editor.type === 'tags'"
    v-model:value="multiValue"
    :options="toOptions(options)"
    multiple
    filterable
    :placeholder="tr('common.select')"
  />
  <NSelect
    v-else-if="editor.type === 'permissionCodes'"
    v-model:value="multiValue"
    :options="codes"
    multiple
    filterable
    :placeholder="tr('roles.permissionHint')"
  />
  <div v-else-if="editor.type === 'menuTree'" class="max-h-64 overflow-y-auto rounded-lg border p-2">
    <NTree
      block-line
      checkable
      cascade
      :data="menuTree"
      :checked-keys="multiValue"
      :default-expand-all="false"
      @update:checked-keys="(keys: Array<string | number>) => (model = keys.map(String))"
    />
  </div>
  <NInput v-else v-model:value="textValue" />
</template>
