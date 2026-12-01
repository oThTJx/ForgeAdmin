<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref } from "vue";
import { cn } from "../../lib/utils";

withDefaults(defineProps<{ align?: "start" | "end"; class?: string }>(), { align: "end", class: "" });

const open = ref(false);
const root = ref<HTMLElement | null>(null);

function onDocumentClick(event: MouseEvent) {
  if (root.value && !root.value.contains(event.target as Node)) open.value = false;
}

onMounted(() => document.addEventListener("mousedown", onDocumentClick));
onBeforeUnmount(() => document.removeEventListener("mousedown", onDocumentClick));
</script>

<template>
  <div ref="root" class="relative">
    <div @click="open = !open">
      <slot name="trigger" />
    </div>
    <div
      v-if="open"
      :class="cn('absolute z-50 mt-2 rounded-xl border border-border bg-popover p-3 shadow-lg', $props.align === 'end' ? 'right-0' : 'left-0', $props.class)"
      @click.stop
    >
      <slot :close="() => (open = false)" />
    </div>
  </div>
</template>
