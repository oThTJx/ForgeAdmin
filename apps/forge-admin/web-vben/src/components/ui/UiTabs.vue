<script setup lang="ts">
import { cn } from "../../lib/utils";

const model = defineModel<string>({ required: true });
defineProps<{ items: Array<{ key: string; label: string }> }>();
</script>

<template>
  <div class="inline-flex flex-wrap items-center gap-1 rounded-lg bg-muted p-1">
    <button
      v-for="item in items"
      :key="item.key"
      type="button"
      :class="
        cn(
          'rounded-md px-3 py-1.5 text-sm font-medium transition-colors',
          model === item.key ? 'bg-card text-foreground shadow-sm' : 'text-muted-foreground hover:text-foreground',
        )
      "
      @click="model = item.key"
    >
      {{ item.label }}
    </button>
  </div>
</template>
