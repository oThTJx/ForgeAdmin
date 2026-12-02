<script setup lang="ts">
import type { ColumnDef } from "@forge/admin-core";
import { formatBytes, formatDateTime, formatNumber } from "@forge/admin-core";
import { tr } from "../../forge-store";
import { computed } from "vue";
import UiBadge from "../ui/UiBadge.vue";

const props = defineProps<{
  column: ColumnDef;
  row: Record<string, unknown>;
  relations?: Map<string, string>;
  locale: "zh-CN" | "en-US";
}>();

const value = computed(() => (props.column.display ? props.column.display(props.row) : props.row[props.column.key]));

const statusLabel = computed(() => {
  const editor = props.column.editor;
  if (editor && (editor.type === "select" || editor.type === "tags")) {
    const option = (editor.options ?? []).find((item) => String(item.value) === String(value.value));
    if (option) return option.labelKey ? tr(option.labelKey) : (option.label ?? String(option.value));
  }
  if (value.value === "active") return tr("common.enabled");
  if (value.value === "disabled") return tr("common.disabled");
  if (value.value === "menu") return tr("menus.menu");
  if (value.value === "dir") return tr("menus.dir");
  if (value.value === "button") return tr("menus.button");
  return String(value.value);
});

const statusVariant = computed<"success" | "destructive" | "warning" | "default">(() => {
  if (value.value === "active" || value.value === "menu") return "success";
  if (value.value === "disabled" || value.value === "button") return "destructive";
  if (value.value === "dir") return "warning";
  return "default";
});
</script>

<template>
  <span v-if="value === null || value === undefined || value === ''" class="text-muted-foreground">-</span>
  <UiBadge v-else-if="column.format === 'status'" :variant="statusVariant">{{ statusLabel }}</UiBadge>
  <UiBadge v-else-if="column.format === 'boolean'" :variant="value ? 'success' : 'secondary'">
    {{ value ? tr("common.yes") : tr("common.no") }}
  </UiBadge>
  <span v-else-if="column.format === 'password'">••••••••</span>
  <span v-else-if="column.format === 'number'">{{ formatNumber(Number(value), locale) }}</span>
  <span v-else-if="column.format === 'datetime'">{{ formatDateTime(value as string | number, locale) }}</span>
  <span v-else-if="column.format === 'unix'">{{ formatDateTime(Number(value), locale) }}</span>
  <span v-else-if="column.format === 'bytes'">{{ formatBytes(Number(value)) }}</span>
  <code v-else-if="column.format === 'json'" class="rounded bg-muted px-1.5 py-0.5 text-xs">{{ JSON.stringify(value) }}</code>
  <span v-else-if="column.format === 'tags' || column.format === 'array'" class="flex flex-wrap gap-1">
    <UiBadge
      v-for="item in Array.isArray(value) ? value : [value]"
      :key="String(item)"
      variant="secondary"
    >
      {{ relations?.get(String(item)) ?? item }}
    </UiBadge>
  </span>
  <span v-else>{{ relations?.get(String(value)) ?? (Array.isArray(value) ? value.join(", ") : value) }}</span>
</template>
