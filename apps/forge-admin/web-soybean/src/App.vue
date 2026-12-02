<script setup lang="ts">
import { store } from "./forge-store";
import { darkTheme, dateEnUS, dateZhCN, enUS, NConfigProvider, NDialogProvider, NMessageProvider, NNotificationProvider, zhCN } from "naive-ui";
import { computed, watch } from "vue";
import { useRoute, useRouter } from "vue-router";
import { themeOverrides } from "./theme";

const route = useRoute();
const router = useRouter();
const booting = store.booting;
const theme = computed(() => (store.isDark.value ? darkTheme : null));
const locale = computed(() => (store.state.locale === "zh-CN" ? zhCN : enUS));
const dateLocale = computed(() => (store.state.locale === "zh-CN" ? dateZhCN : dateEnUS));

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
  <NConfigProvider :theme="theme" :theme-overrides="themeOverrides" :locale="locale" :date-locale="dateLocale">
    <NMessageProvider>
      <NDialogProvider>
        <NNotificationProvider>
          <div v-if="booting" class="flex h-screen items-center justify-center gap-2 text-app-muted">
            <span class="size-5 animate-spin rounded-full border-2 border-brand border-t-transparent" />
            <span class="text-sm">Loading…</span>
          </div>
          <router-view v-else />
        </NNotificationProvider>
      </NDialogProvider>
    </NMessageProvider>
  </NConfigProvider>
</template>
