<script setup lang="ts">
import { store } from "./forge-store";
import { Loader2 } from "lucide-vue-next";
import { watch } from "vue";
import { useRoute, useRouter } from "vue-router";
import { Toaster } from "vue-sonner";
import ConfirmHost from "./components/ConfirmHost.vue";

const route = useRoute();
const router = useRouter();
const booting = store.booting;

watch(
  [() => store.state.identity, () => route.path],
  ([identity, path]) => {
    if (identity === null && path !== "/login") void router.replace("/login");
    else if (identity && path === "/login") void router.replace(store.home.value);
  },
  { immediate: true },
);
</script>

<template>
  <div v-if="booting" class="flex h-screen items-center justify-center gap-2 bg-background text-muted-foreground">
    <Loader2 class="size-5 animate-spin" />
    <span class="text-sm">Loading…</span>
  </div>
  <router-view v-else />
  <Toaster rich-colors position="top-right" close-button />
  <ConfirmHost />
</template>
