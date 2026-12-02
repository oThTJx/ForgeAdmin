<script setup lang="ts">
import type { ColumnDef, SelectOption } from "@forge/admin-core";
import { client } from "../../forge-client"
import { store, tr } from "../../forge-store"
import { loadOptions } from "../../forge-options";
import { computed, onMounted, ref, watch } from "vue";
import UiInput from "../ui/UiInput.vue";
import UiMultiSelect from "../ui/UiMultiSelect.vue";
import UiSelect from "../ui/UiSelect.vue";
import UiSwitch from "../ui/UiSwitch.vue";
import UiTextarea from "../ui/UiTextarea.vue";

const props = defineProps<{ column: ColumnDef }>();
const model = defineModel<unknown>();

const editor = computed(() => props.column.editor ?? { type: "text" as const });
const options = ref<SelectOption[]>([]);
const codes = ref<SelectOption[]>([]);
const menuRows = ref<Array<{ id: string; title: string; depth: number }>>([]);

const textValue = computed({
  get: () => (model.value as string) ?? "",
  set: (value: string) => (model.value = value),
});
const numberValue = computed({
  get: () => (model.value as number | undefined) ?? "",
  set: (value: string | number) => (model.value = value === "" ? undefined : Number(value)),
});
const switchValue = computed({
  get: () => Boolean(model.value),
  set: (value: boolean) => (model.value = value),
});
const singleValue = computed({
  get: () => (model.value === undefined || model.value === null || model.value === "" ? undefined : String(model.value)),
  set: (value: string | undefined) => (model.value = value),
});
const multiValue = computed({
  get: () => (Array.isArray(model.value) ? model.value.map(String) : []),
  set: (value: string[]) => (model.value = value),
});
const textareaRows = computed(() => (editor.value.type === "textarea" ? (editor.value.rows ?? 3) : 3));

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
      codes.value = (body.data ?? []).map((code) => ({ value: code, label: code }));
    } catch {
      codes.value = [];
    }
    return;
  }
  if (current.type === "menuTree") {
    try {
      const body = await client.get<{
        data: Array<{
          id: string;
          parent_id?: string | null;
          title: string;
          title_i18n?: Record<string, string> | null;
          sort?: number;
        }>;
      }>("/admin/menus?_limit=200");
      const rows = body.data ?? [];
      const byParent = new Map<string | null, typeof rows>();
      for (const row of rows) {
        const key = row.parent_id ?? null;
        const list = byParent.get(key) ?? [];
        list.push(row);
        byParent.set(key, list);
      }
      const out: Array<{ id: string; title: string; depth: number }> = [];
      const walk = (parent: string | null, depth: number) => {
        for (const row of (byParent.get(parent) ?? []).sort((a, b) => Number(a.sort ?? 0) - Number(b.sort ?? 0))) {
          out.push({
            id: row.id,
            title: row.title_i18n?.[store.state.locale] ?? row.title,
            depth,
          });
          walk(row.id, depth + 1);
        }
      };
      walk(null, 0);
      menuRows.value = out;
    } catch {
      menuRows.value = [];
    }
  }
}

onMounted(() => void loadData());
watch(editor, () => void loadData());
</script>

<template>
  <UiInput v-if="editor.type === 'password'" v-model="textValue" type="password" :placeholder="tr('users.passwordRule')" autocomplete="new-password" />
  <UiTextarea v-else-if="editor.type === 'textarea'" v-model="textValue" :rows="textareaRows" />
  <UiInput v-else-if="editor.type === 'number'" v-model="numberValue" type="number" />
  <UiSwitch v-else-if="editor.type === 'switch'" v-model="switchValue" />
  <UiSelect
    v-else-if="editor.type === 'select'"
    v-model="singleValue"
    :options="options"
    :placeholder="tr('common.select')"
  />
  <UiSelect
    v-else-if="editor.type === 'asyncSelect' && !editor.multiple"
    v-model="singleValue"
    :options="options"
    :placeholder="tr('common.select')"
  />
  <UiMultiSelect
    v-else-if="editor.type === 'asyncSelect' && editor.multiple"
    v-model="multiValue"
    :options="options"
    :placeholder="tr('common.select')"
  />
  <UiMultiSelect
    v-else-if="editor.type === 'tags'"
    v-model="multiValue"
    :options="options"
    :placeholder="tr('common.select')"
  />
  <UiMultiSelect
    v-else-if="editor.type === 'permissionCodes'"
    v-model="multiValue"
    :options="codes"
    :placeholder="tr('roles.permissionHint')"
  />
  <div v-else-if="editor.type === 'menuTree'" class="max-h-60 space-y-0.5 overflow-y-auto rounded-lg border bg-muted/30 p-2">
    <label
      v-for="row in menuRows"
      :key="row.id"
      class="flex cursor-pointer items-center gap-2 rounded px-1 py-1 text-sm hover:bg-accent"
      :style="{ paddingLeft: `${8 + row.depth * 14}px` }"
    >
      <input
        type="checkbox"
        class="size-4 accent-primary"
        :checked="multiValue.includes(row.id)"
        @change="
          multiValue = multiValue.includes(row.id)
            ? multiValue.filter((id) => id !== row.id)
            : [...multiValue, row.id]
        "
      />
      {{ row.title }}
    </label>
  </div>
  <UiInput v-else v-model="textValue" />
</template>
