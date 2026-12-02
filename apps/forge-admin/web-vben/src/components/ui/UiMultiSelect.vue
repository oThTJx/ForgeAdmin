<script setup lang="ts">
import type { SelectOption } from "@forge/admin-core";
import { tr } from "../../forge-store";
import { ChevronDown } from "lucide-vue-next";
import { computed, onBeforeUnmount, onMounted, ref } from "vue";
import { cn } from "../../lib/utils";

const model = defineModel<string[]>({ default: () => [] });
const props = withDefaults(
  defineProps<{ options: SelectOption[]; placeholder?: string; class?: string }>(),
  { placeholder: "", class: "" },
);

const open = ref(false);
const query = ref("");
const root = ref<HTMLElement | null>(null);

const labels = computed(
  () => new Map(props.options.map((option) => [String(option.value), option.label ?? String(option.value)])),
);
const filtered = computed(() =>
  query.value
    ? props.options.filter((option) =>
        String(labels.value.get(String(option.value))).toLowerCase().includes(query.value.toLowerCase()),
      )
    : props.options,
);

function toggle(id: string) {
  model.value = model.value.includes(id) ? model.value.filter((item) => item !== id) : [...model.value, id];
}

function onDocumentClick(event: MouseEvent) {
  if (root.value && !root.value.contains(event.target as Node)) open.value = false;
}

onMounted(() => document.addEventListener("mousedown", onDocumentClick));
onBeforeUnmount(() => document.removeEventListener("mousedown", onDocumentClick));
</script>

<template>
  <div ref="root" :class="cn('relative', $props.class)">
    <button
      type="button"
      class="flex h-9 w-full items-center justify-between gap-2 rounded-lg border border-input bg-card px-3 text-sm shadow-sm"
      @click="open = !open"
    >
      <span :class="cn('truncate', !model.length && 'text-muted-foreground')">
        {{ model.length ? model.map((id) => labels.get(id) ?? id).join(', ') : placeholder || tr('common.select') }}
      </span>
      <ChevronDown class="size-4 opacity-60" />
    </button>
    <div
      v-if="open"
      class="absolute z-50 mt-1 w-full min-w-64 rounded-lg border border-border bg-popover p-2 shadow-lg"
    >
      <input
        v-model="query"
        :placeholder="placeholder"
        class="mb-2 h-8 w-full rounded-md border border-input bg-card px-2 text-sm"
      />
      <div class="max-h-60 space-y-0.5 overflow-y-auto">
        <label
          v-for="option in filtered"
          :key="String(option.value)"
          class="flex cursor-pointer items-center gap-2 rounded-md px-2 py-1.5 text-sm hover:bg-accent"
        >
          <input
            type="checkbox"
            class="size-4 accent-primary"
            :checked="model.includes(String(option.value))"
            @change="toggle(String(option.value))"
          />
          <span class="truncate">{{ option.labelKey ? tr(option.labelKey) : option.label ?? option.value }}</span>
        </label>
      </div>
    </div>
  </div>
</template>
