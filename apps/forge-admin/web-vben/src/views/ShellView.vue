<script setup lang="ts">
import { adminApi } from "../forge-client"
import { store, tr, type ThemeMode } from "../forge-store";
import { menuTrail, timeAgo, type NotificationRow } from "@forge/admin-core";
import {
  Bell,
  ChevronDown,
  ChevronRight,
  Home,
  Languages,
  Loader2,
  LogOut,
  Menu as MenuIcon,
  Moon,
  PanelLeft,
  Search,
  Settings2,
  Sun,
  User,
  X,
} from "lucide-vue-next";
import { computed, onBeforeUnmount, onMounted, ref, watch } from "vue";
import { useRoute, useRouter } from "vue-router";
import { toast } from "vue-sonner";
import SidebarNav from "../components/SidebarNav.vue";
import UiButton from "../components/ui/UiButton.vue";
import UiDialog from "../components/ui/UiDialog.vue";
import UiInput from "../components/ui/UiInput.vue";
import UiPopover from "../components/ui/UiPopover.vue";
import { registry } from "../registry";

type Tab = { path: string; title: string; componentKey: string; closable: boolean };

const route = useRoute();
const router = useRouter();
const nav = store.nav;
const flat = store.flat;
const tree = computed(() => store.state.tree ?? []);
const identity = computed(() => store.state.identity);
const activePath = computed(() => route.path);
const themeMode = computed(() => store.state.themeMode);
const dark = store.isDark;
const locale = computed(() => store.state.locale);
const collapsed = ref(localStorage.getItem("forge_vben_collapsed") === "1");
const mobileOpen = ref(false);
const settingsOpen = ref(false);
const commandOpen = ref(false);
const commandQuery = ref("");
const tabs = ref<Tab[]>([]);
const notifications = ref<NotificationRow[]>([]);
const unread = ref(0);

const trail = computed(() => {
  const items = menuTrail(tree.value, activePath.value, locale.value);
  if (items.length) return items;
  if (activePath.value === "/profile") return [tr("layout.profile")];
  return [];
});

function toTab(item: { path: string; title: string; componentKey: string }, closable: boolean): Tab {
  return { path: item.path, title: item.title, componentKey: item.componentKey, closable };
}

watch(
  [flat, activePath],
  () => {
    const items = flat.value;
    if (!items || !items.length) return;
    const target = items.find((item) => item.path === activePath.value);
    if (!target) {
      if (activePath.value !== store.home.value) void router.replace(store.home.value);
      return;
    }
    const root = items[0];
    if (root && !tabs.value.some((tab) => tab.path === root.path)) {
      tabs.value.push(toTab(root, false));
    }
    if (!tabs.value.some((tab) => tab.path === target.path)) {
      tabs.value.push(toTab(target, target.path !== store.home.value));
    }
  },
  { immediate: true },
);

watch(locale, () => {
  tabs.value = tabs.value.map((tab) => {
    const item = flat.value?.find((entry) => entry.path === tab.path);
    return item ? { ...tab, title: item.title } : tab;
  });
});

function toggleCollapsed() {
  collapsed.value = !collapsed.value;
  localStorage.setItem("forge_vben_collapsed", collapsed.value ? "1" : "0");
}

function navigate(path: string) {
  void router.push(path);
  mobileOpen.value = false;
}

function closeTab(path: string) {
  const tab = tabs.value.find((item) => item.path === path);
  if (!tab?.closable) return;
  tabs.value = tabs.value.filter((item) => item.path !== path);
  if (route.path === path) void router.push(tabs.value.at(-1)?.path ?? store.home.value);
}

function closeOthers(path: string) {
  tabs.value = tabs.value.filter((tab) => !tab.closable || tab.path === path);
  if (route.path !== path) void router.push(path);
}

function closeAll() {
  tabs.value = tabs.value.filter((tab) => !tab.closable);
  void router.push(store.home.value);
}

async function loadNotifications() {
  try {
    const body = await adminApi.notifications(8);
    notifications.value = body.data ?? [];
    unread.value = body.unread ?? 0;
  } catch {
    /* shell must not break */
  }
}

async function markAllRead() {
  try {
    await adminApi.markAllNotificationsRead();
    toast.success(tr("notifications.markAllRead"));
    await loadNotifications();
  } catch (error) {
    toast.error((error as Error).message);
  }
}

async function openNotification(row: NotificationRow) {
  if (!row.read_at_unix) {
    try {
      await adminApi.markNotificationsRead([row.id]);
    } catch {
      /* reconcile later */
    }
    void loadNotifications();
  }
  if (row.link) navigate(row.link);
}

const commandItems = computed(() => {
  const needle = commandQuery.value.trim().toLowerCase();
  const items = [
    ...(flat.value ?? []).map((item) => ({ path: item.path, title: item.title, hint: item.componentKey })),
    { path: "/profile", title: tr("layout.profile"), hint: "profile" },
  ];
  return needle
    ? items.filter(
        (item) =>
          item.title.toLowerCase().includes(needle) ||
          item.path.toLowerCase().includes(needle) ||
          item.hint.toLowerCase().includes(needle),
      )
    : items;
});

function runCommand(path: string) {
  commandOpen.value = false;
  commandQuery.value = "";
  navigate(path);
}

function onKey(event: KeyboardEvent) {
  if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === "k") {
    event.preventDefault();
    commandOpen.value = !commandOpen.value;
  }
}

let timer: number | undefined;
onMounted(() => {
  window.addEventListener("keydown", onKey);
  void loadNotifications();
  timer = window.setInterval(() => void loadNotifications(), 60_000);
});
onBeforeUnmount(() => {
  window.removeEventListener("keydown", onKey);
  if (timer) window.clearInterval(timer);
});

async function logout() {
  await store.logout();
  await router.replace("/login");
}

const themes: Array<{ value: ThemeMode; label: string }> = [
  { value: "light", label: tr("theme.light") },
  { value: "dark", label: tr("theme.dark") },
  { value: "system", label: tr("theme.system") },
];
</script>

<template>
  <div class="min-h-screen bg-background">
    <div v-if="mobileOpen" class="fixed inset-0 z-40 bg-black/45 lg:hidden" @click="mobileOpen = false" />
    <aside
      class="fixed inset-y-0 left-0 z-50 flex w-60 flex-col border-r border-border bg-sidebar transition-transform lg:z-30 lg:translate-x-0"
      :class="[collapsed ? 'lg:w-16' : 'lg:w-60', mobileOpen ? 'translate-x-0' : '-translate-x-full']"
    >
      <div class="flex h-14 items-center gap-2 px-4" :class="collapsed && 'justify-center px-0'">
        <span class="flex size-8 items-center justify-center rounded-lg bg-primary text-sm font-bold text-primary-foreground shadow-sm">F</span>
        <div v-if="!collapsed" class="flex flex-col leading-tight">
          <span class="text-sm font-semibold">Forge Admin</span>
          <span class="text-[10px] uppercase tracking-widest text-muted-foreground">vben</span>
        </div>
        <UiButton variant="ghost" size="icon" class="ml-auto lg:hidden" @click="mobileOpen = false">
          <X class="size-4" />
        </UiButton>
      </div>
      <nav class="flex-1 space-y-0.5 overflow-y-auto px-2 pb-4">
        <SidebarNav v-for="node in nav" :key="node.key" :node="node" :collapsed="collapsed" :active="activePath" @navigate="navigate" />
      </nav>
      <div class="flex items-center justify-between border-t px-4 py-3 text-xs text-muted-foreground" :class="collapsed && 'justify-center px-0'">
        <span v-if="!collapsed">v0.1</span>
        <UiButton variant="ghost" size="icon" class="hidden lg:inline-flex" @click="toggleCollapsed">
          <PanelLeft class="size-4" />
        </UiButton>
      </div>
    </aside>

    <div class="flex min-h-screen flex-col transition-[padding]" :class="collapsed ? 'lg:pl-16' : 'lg:pl-60'">
      <header class="sticky top-0 z-20 flex h-14 items-center gap-2 border-b border-border bg-background/80 px-3 backdrop-blur lg:px-5">
        <UiButton variant="ghost" size="icon" class="lg:hidden" @click="mobileOpen = true">
          <MenuIcon class="size-4" />
        </UiButton>
        <div class="flex min-w-0 items-center gap-1.5 text-sm text-muted-foreground">
          <Home class="size-3.5" />
          <span v-for="(item, index) in trail" :key="`${item}-${index}`" class="flex min-w-0 items-center gap-1.5">
            <ChevronRight class="size-3.5 opacity-50" />
            <span class="truncate" :class="index === trail.length - 1 && 'font-medium text-foreground'">{{ item }}</span>
          </span>
        </div>
        <div class="ml-auto flex items-center gap-1">
          <UiButton variant="outline" size="sm" class="hidden gap-2 text-muted-foreground sm:inline-flex" @click="commandOpen = true">
            <Search class="size-3.5" />
            <span>{{ tr("common.search") }}</span>
            <kbd class="rounded border px-1 text-[10px]">Ctrl K</kbd>
          </UiButton>
          <UiPopover class="w-80 p-0">
            <template #trigger>
              <UiButton variant="ghost" size="icon" class="relative">
                <Bell class="size-4" />
                <span v-if="unread" class="absolute right-1.5 top-1.5 flex size-4 items-center justify-center rounded-full bg-destructive text-[9px] font-semibold text-destructive-foreground">
                  {{ unread > 9 ? "9+" : unread }}
                </span>
              </UiButton>
            </template>
            <div class="flex items-center justify-between border-b px-3 py-2">
              <span class="text-sm font-medium">{{ tr("layout.notifications") }}</span>
              <UiButton variant="link" size="sm" :disabled="!unread" @click="markAllRead">{{ tr("notifications.markAllRead") }}</UiButton>
            </div>
            <div class="max-h-80 overflow-y-auto">
              <button
                v-for="row in notifications"
                :key="row.id"
                type="button"
                class="block w-full border-b px-3 py-2 text-left last:border-0 hover:bg-muted/60"
                :class="row.read_at_unix ? 'opacity-60' : ''"
                @click="openNotification(row)"
              >
                <div class="flex items-center justify-between gap-2">
                  <span class="text-sm font-medium">{{ row.title }}</span>
                  <span class="text-[10px] text-muted-foreground">{{ timeAgo(row.created_at_unix, locale) }}</span>
                </div>
                <p class="mt-0.5 text-xs text-muted-foreground">{{ row.body }}</p>
              </button>
              <p v-if="!notifications.length" class="px-3 py-8 text-center text-sm text-muted-foreground">{{ tr("notifications.empty") }}</p>
            </div>
          </UiPopover>
          <UiButton variant="ghost" size="icon" @click="store.setThemeMode(dark ? 'light' : 'dark')">
            <Sun v-if="dark" class="size-4" />
            <Moon v-else class="size-4" />
          </UiButton>
          <UiButton variant="ghost" size="icon" @click="settingsOpen = true">
            <Settings2 class="size-4" />
          </UiButton>
          <UiPopover>
            <template #trigger>
              <UiButton variant="ghost" size="icon"><Languages class="size-4" /></UiButton>
            </template>
            <div class="space-y-1">
              <button type="button" class="block w-full rounded-md px-3 py-1.5 text-left text-sm hover:bg-accent" @click="store.setLocale('zh-CN')">简体中文</button>
              <button type="button" class="block w-full rounded-md px-3 py-1.5 text-left text-sm hover:bg-accent" @click="store.setLocale('en-US')">English</button>
            </div>
          </UiPopover>
          <div class="mx-1 h-6 w-px bg-border" />
          <UiPopover>
            <template #trigger>
              <button type="button" class="flex items-center gap-2 rounded-full px-1.5 py-1 hover:bg-accent">
                <span class="flex size-7 items-center justify-center rounded-full bg-primary/10 text-xs font-semibold text-primary">
                  {{ (identity?.username ?? "U").slice(0, 1).toUpperCase() }}
                </span>
                <span class="hidden text-sm font-medium sm:inline">{{ identity?.username }}</span>
              </button>
            </template>
            <div class="w-44 space-y-1">
              <p class="px-2 py-1 text-xs text-muted-foreground">{{ identity?.username }}</p>
              <div class="h-px bg-border" />
              <button type="button" class="flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-sm hover:bg-accent" @click="navigate('/profile')">
                <User class="size-4" /> {{ tr("layout.profile") }}
              </button>
              <button type="button" class="flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-sm text-destructive hover:bg-accent" @click="logout">
                <LogOut class="size-4" /> {{ tr("auth.logout") }}
              </button>
            </div>
          </UiPopover>
        </div>
      </header>

      <div class="sticky top-14 z-10 flex items-center gap-1 overflow-x-auto border-b border-border bg-background/70 px-2 py-1.5 backdrop-blur">
        <div
          v-for="tab in tabs"
          :key="tab.path"
          class="group flex shrink-0 items-center gap-1 rounded-md border px-2.5 py-1 text-xs transition-colors"
          :class="tab.path === activePath ? 'border-border bg-card font-medium shadow-sm' : 'border-transparent text-muted-foreground hover:bg-muted/60'"
        >
          <button type="button" class="flex items-center gap-1.5" @click="navigate(tab.path)">
            <Home v-if="tab.path === store.home.value" class="size-3" />
            {{ tab.title }}
          </button>
          <button v-if="tab.closable" type="button" class="rounded p-0.5 opacity-0 group-hover:opacity-100" @click.stop="closeTab(tab.path)">
            <X class="size-3" />
          </button>
        </div>
        <UiPopover v-if="tabs.length" class="w-40">
          <template #trigger>
            <UiButton variant="ghost" size="icon" class="size-6"><ChevronDown class="size-3" /></UiButton>
          </template>
          <div class="space-y-1">
            <button type="button" class="block w-full rounded px-2 py-1 text-left text-sm hover:bg-accent" @click="closeOthers(activePath)">{{ tr("common.closeOthers") }}</button>
            <button type="button" class="block w-full rounded px-2 py-1 text-left text-sm hover:bg-accent" @click="closeAll">{{ tr("common.closeAll") }}</button>
          </div>
        </UiPopover>
      </div>

      <main class="flex-1 p-4 lg:p-6">
        <div class="mx-auto w-full max-w-[1600px]">
          <template v-if="tabs.length">
            <div v-for="tab in tabs" v-show="tab.path === activePath" :key="tab.path">
              <Suspense>
                <component :is="registry[tab.componentKey]" v-if="registry[tab.componentKey]" />
                <p v-else class="py-24 text-center text-sm text-muted-foreground">{{ tr("common.unknownPage") }} {{ tab.componentKey }}</p>
                <template #fallback>
                  <div class="flex justify-center py-24"><Loader2 class="size-6 animate-spin text-muted-foreground" /></div>
                </template>
              </Suspense>
            </div>
          </template>
          <div v-else class="flex justify-center py-24"><Loader2 class="size-6 animate-spin text-muted-foreground" /></div>
        </div>
      </main>
    </div>

    <UiDialog v-model:open="commandOpen" hide-close class="max-w-xl p-2">
      <div class="flex items-center gap-2 border-b px-2 py-1">
        <Search class="size-4 text-muted-foreground" />
        <UiInput v-model="commandQuery" :placeholder="tr('common.searchPlaceholder')" class="border-0 bg-transparent shadow-none focus-visible:ring-0" />
        <kbd class="rounded border px-1.5 text-[10px] text-muted-foreground">Esc</kbd>
      </div>
      <div class="max-h-80 overflow-y-auto p-1">
        <button
          v-for="item in commandItems"
          :key="item.path"
          type="button"
          class="flex w-full items-center justify-between rounded-md px-3 py-2 text-left text-sm hover:bg-accent"
          @click="runCommand(item.path)"
        >
          <span class="flex items-center gap-2">
            <span class="rounded-full bg-secondary px-1.5 py-0.5 font-mono text-[10px]">{{ item.hint }}</span>
            {{ item.title }}
          </span>
          <code class="text-xs text-muted-foreground">{{ item.path }}</code>
        </button>
        <p v-if="!commandItems.length" class="py-10 text-center text-sm text-muted-foreground">{{ tr("common.noData") }}</p>
      </div>
    </UiDialog>

    <UiDialog v-model:open="settingsOpen" :title="tr('theme.title')" class="max-w-md">
      <div class="space-y-5">
        <div class="space-y-2">
          <p class="text-sm font-medium">{{ tr("theme.mode") }}</p>
          <div class="grid grid-cols-3 gap-2">
            <UiButton
              v-for="mode in themes"
              :key="mode.value"
              :variant="themeMode === mode.value ? 'default' : 'outline'"
              size="sm"
              @click="store.setThemeMode(mode.value)"
            >
              {{ mode.label }}
            </UiButton>
          </div>
        </div>
        <div class="space-y-2">
          <p class="text-sm font-medium">{{ tr("layout.language") }}</p>
          <div class="grid grid-cols-2 gap-2">
            <UiButton :variant="locale === 'zh-CN' ? 'default' : 'outline'" size="sm" @click="store.setLocale('zh-CN')">简体中文</UiButton>
            <UiButton :variant="locale === 'en-US' ? 'default' : 'outline'" size="sm" @click="store.setLocale('en-US')">English</UiButton>
          </div>
        </div>
      </div>
    </UiDialog>
  </div>
</template>
