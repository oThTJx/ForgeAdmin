<script setup lang="ts">
import { cn } from "../lib/utils";

withDefaults(defineProps<{ title: string; description?: string; class?: string }>(), {
  description: "",
  class: "",
});
</script>

<template>
  <div :class="cn('mb-4 flex flex-wrap items-end justify-between gap-3', $props.class)">
    <div>
      <h1 class="text-xl font-semibold tracking-tight">{{ title }}</h1>
      <p v-if="description" class="mt-1 text-sm text-muted-foreground">{{ description }}</p>
    </div>
    <div class="flex flex-wrap items-center gap-2"><slot name="actions" /></div>
  </div>
</template>
