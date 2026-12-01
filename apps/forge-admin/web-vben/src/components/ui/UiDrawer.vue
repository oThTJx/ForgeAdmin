<script setup lang="ts">
import { X } from "lucide-vue-next";
import { onBeforeUnmount, watch } from "vue";
import { cn } from "../../lib/utils";

const open = defineModel<boolean>("open", { default: false });
withDefaults(defineProps<{ title?: string; class?: string }>(), { title: "", class: "" });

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
    <div v-if="open" class="fixed inset-0 z-50">
      <div class="absolute inset-0 bg-black/45 backdrop-blur-[2px]" @click="open = false" />
      <div
        role="dialog"
        aria-modal="true"
        :class="
          cn('absolute inset-y-0 right-0 flex w-full max-w-xl flex-col border-l border-border bg-card shadow-2xl', $props.class)
        "
      >
        <div class="flex items-center justify-between border-b px-6 py-4">
          <h2 class="text-lg font-semibold">{{ title }}</h2>
          <button type="button" class="rounded-md p-1 text-muted-foreground hover:bg-accent" @click="open = false">
            <X class="size-4" />
          </button>
        </div>
        <div class="flex-1 overflow-y-auto px-6 py-5">
          <slot />
        </div>
        <div v-if="$slots.footer" class="flex justify-end gap-2 border-t px-6 py-4">
          <slot name="footer" />
        </div>
      </div>
    </div>
  </Teleport>
</template>
