<script setup lang="ts">
import { tr } from "../../forge-store";
import type { SelectOption } from "@forge/admin-core";
import { ChevronDown } from "lucide-vue-next";
import { computed } from "vue";
import { cn } from "../../lib/utils";

const model = defineModel<string | undefined>({ default: undefined });
withDefaults(
  defineProps<{ options: SelectOption[]; placeholder?: string; class?: string; disabled?: boolean }>(),
  { placeholder: "", class: "", disabled: false },
);

const value = computed(() => (model.value === undefined || model.value === null || model.value === "" ? "__none" : String(model.value)));
</script>

<template>
  <div :class="cn('relative', $props.class)">
    <select
      :value="value"
      :disabled="disabled"
      class="h-9 w-full appearance-none rounded-lg border border-input bg-card px-3 pr-8 text-sm shadow-sm focus:outline-none focus:ring-2 focus:ring-ring disabled:opacity-50"
      @change="model = ($event.target as HTMLSelectElement).value === '__none' ? undefined : ($event.target as HTMLSelectElement).value"
    >
      <option value="__none">{{ placeholder || '—' }}</option>
      <option v-for="option in options" :key="String(option.value)" :value="String(option.value)">
        {{ option.labelKey ? tr(option.labelKey) : option.label ?? option.value }}
      </option>
    </select>
    <ChevronDown class="pointer-events-none absolute right-2.5 top-2.5 size-4 opacity-60" />
  </div>
</template>
