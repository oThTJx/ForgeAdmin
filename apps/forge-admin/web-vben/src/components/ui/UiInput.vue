<script setup lang="ts">
import { cn } from "../../lib/utils";

const model = defineModel<string | number | undefined>({ default: "" });
withDefaults(
  defineProps<{
    type?: string;
    placeholder?: string;
    disabled?: boolean;
    class?: string;
    autocomplete?: string;
  }>(),
  { type: "text", placeholder: "", disabled: false, class: "", autocomplete: "off" },
);
</script>

<template>
  <input
    v-model="model"
    :type="type"
    :placeholder="placeholder"
    :disabled="disabled"
    :autocomplete="autocomplete"
    :class="
      cn(
        'flex h-9 w-full rounded-lg border border-input bg-card px-3 py-1 text-sm shadow-sm transition-colors placeholder:text-muted-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring disabled:cursor-not-allowed disabled:opacity-50',
        $props.class,
      )
    "
  />
</template>
