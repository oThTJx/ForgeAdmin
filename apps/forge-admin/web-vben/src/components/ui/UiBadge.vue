<script setup lang="ts">
import { computed } from "vue";
import { cn } from "../../lib/utils";

const props = withDefaults(
  defineProps<{
    variant?: "default" | "secondary" | "success" | "warning" | "destructive" | "outline";
    class?: string;
  }>(),
  { variant: "default", class: "" },
);

const variants: Record<string, string> = {
  default: "border-transparent bg-primary/10 text-primary",
  secondary: "border-transparent bg-secondary text-secondary-foreground",
  success: "border-transparent bg-emerald-500/10 text-emerald-600 dark:text-emerald-400",
  warning: "border-transparent bg-amber-500/10 text-amber-600 dark:text-amber-400",
  destructive: "border-transparent bg-destructive/10 text-destructive",
  outline: "text-foreground",
};

const classes = computed(() =>
  cn("inline-flex items-center rounded-full border px-2 py-0.5 text-xs font-medium", variants[props.variant], props.class),
);
</script>

<template>
  <span :class="classes"><slot /></span>
</template>
