<script setup lang="ts">
import { X } from "lucide-vue-next";
import { onBeforeUnmount, watch } from "vue";
import { cn } from "../../lib/utils";

const open = defineModel<boolean>("open", { default: false });
withDefaults(defineProps<{ title?: string; description?: string; class?: string; hideClose?: boolean }>(), {
  title: "",
  description: "",
  class: "",
  hideClose: false,
});

const onKey = (event: KeyboardEvent) => {
  if (event.key === "Escape") open.value = false;
};

watch(open, (value) => {
  document.body.style.overflow = value ? "hidden" : "";
  if (value) window.addEventListener("keydown", onKey);
  else window.removeEventListener("keydown", onKey);
});

onBeforeUnmount(() => {
  document.body.style.overflow = "";
  window.removeEventListener("keydown", onKey);
});
</script>

<template>
  <Teleport to="body">
    <div v-if="open" class="fixed inset-0 z-50 flex items-center justify-center p-4">
      <div class="absolute inset-0 bg-black/45 backdrop-blur-[2px]" @click="open = false" />
      <div
        role="dialog"
        aria-modal="true"
        :class="
          cn(
            'relative z-10 grid w-full max-w-lg gap-4 rounded-xl border border-border bg-card p-6 shadow-xl',
            $props.class,
          )
        "
      >
        <div v-if="title || description" class="space-y-1.5">
          <h2 v-if="title" class="text-lg font-semibold tracking-tight">{{ title }}</h2>
          <p v-if="description" class="text-sm text-muted-foreground">{{ description }}</p>
        </div>
        <slot />
        <div v-if="$slots.footer" class="flex justify-end gap-2">
          <slot name="footer" />
        </div>
        <button
          v-if="!hideClose"
          type="button"
          class="absolute right-4 top-4 rounded-md p-1 text-muted-foreground transition-colors hover:bg-accent hover:text-foreground"
          @click="open = false"
        >
          <X class="size-4" />
        </button>
      </div>
    </div>
  </Teleport>
</template>
