<script setup lang="ts">
import { cn } from "../../lib/utils";

const model = defineModel<string>({ default: "" });
withDefaults(defineProps<{ rows?: number; placeholder?: string; class?: string }>(), {
  rows: 3,
  placeholder: "",
  class: "",
});
</script>

<template>
  <textarea
    v-model="model"
    :rows="rows"
    :placeholder="placeholder"
    :class="
      cn(
        'flex min-h-20 w-full rounded-lg border border-input bg-card px-3 py-2 text-sm shadow-sm placeholder:text-muted-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring',
        $props.class,
      )
    "
  />
</template>
