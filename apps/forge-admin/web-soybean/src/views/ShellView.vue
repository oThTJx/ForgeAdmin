<script setup lang="ts">
import { adminApi } from "../forge-client"
import { store, tr, type ThemeMode } from "../forge-store";
import { menuTrail, timeAgo, type NotificationRow, type NavNode } from "@forge/admin-core";
import {
  Activity,
  Bell,
  BookOpen,
  Boxes,
  Building2,
  ChevronDown,
  Contact,
  Database,
  FolderOpen,
  Home,
  Languages,
  LayoutDashboard,
  LogOut,
  Menu as MenuIcon,
  MonitorSmartphone,
  Moon,
  ScrollText,
  Search,
  Server,
  Settings2,
  ShieldCheck,
  Sun,
  User,
  Users,
  X,
  type LucideIcon,
} from "lucide-vue-next";
import {
  NAvatar,
  NBadge,
  NBreadcrumb,
  NBreadcrumbItem,
  NButton,
  NDrawer,
  NDrawerContent,
  NDropdown,
  NInput,
  NLayout,
  NLayoutContent,
  NLayoutHeader,
  NLayoutSider,
  NMenu,
  NModal,
  NPopover,
  NRadioButton,
  NRadioGroup,
  NTag,
  useMessage,
  type MenuOption,
} from "naive-ui";
import { computed, h, onBeforeUnmount, onMounted, ref, watch } from "vue";
import { useRoute, useRouter } from "vue-router";
import { registry } from "../registry";

type Tab = { path: string; title: string; componentKey: string; closable: boolean };

const route = useRoute();
const router = useRouter();
const message = useMessage();
const nav = store.nav;
const flat = store.flat;
const tree = computed(() => store.state.tree ?? []);
const identity = computed(() => store.state.identity);
const activePath = computed(() => route.path);
const dark = store.isDark;
const locale = computed(() => store.state.locale);
const themeMode = computed(() => store.state.themeMode);
const collapsed = ref(localStorage.getItem("forge_soybean_collapsed") === "1");
const mobileOpen = ref(false);
const settingsOpen = ref(false);
const commandOpen = ref(false);
const commandQuery = ref("");
const tabs = ref<Tab[]>([]);
const notifications = ref<NotificationRow[]>([]);
const unread = ref(0);

const icons: Record<string, LucideIcon> = {
  dashboard: LayoutDashboard,
  users: Users,
  roles: ShieldCheck,
  menus: MenuIcon,
  depts: Building2,
  dicts: BookOpen,
  params: Settings2,
  sessions: MonitorSmartphone,
  "login-logs": ScrollText,
  audit: Activity,
  monitor: Server,
  jobs: Database,
  files: FolderOpen,
  orders: Boxes,
  crm: Contact,
  profile: User,
};

function toOptions(nodes: NavNode[]): MenuOption[] {
  return nodes.map((node) => {
    const icon = icons[node.iconKey] ?? Boxes;
    return {
      label: node.title,
      key: node.path ?? node.key,
      icon: () => h(icon, { size: 18 }),
      children: node.children?.length ? toOptions(node.children) : undefined,
    } as MenuOption;
  });
}

const menuOptions = computed(() => toOptions(nav.value));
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
    if (root && !tabs.value.some((tab) => tab.path === root.path)) tabs.value.push(toTab(root, false));
    if (!tabs.value.some((tab) => tab.path === target.path)) tabs.value.push(toTab(target, target.path !== store.home.value));
  },
  { immediate: true },
);

watch(locale, () => {
  tabs.value = tabs.value.map((tab) => {
    const item = flat.value?.find((entry) => entry.path === tab.path);
    return item ? { ...tab, title: item.title } : tab;
  });
});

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

function setCollapsed(value: boolean) {
  collapsed.value = value;
  localStorage.setItem("forge_soybean_collapsed", value ? "1" : "0");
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
    message.success(tr("notifications.markAllRead"));
    await loadNotifications();
  } catch (error) {
    message.error((error as Error).message);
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

const userOptions = computed(() => [
  { label: tr("layout.profile"), key: "profile", icon: () => h(User, { size: 16 }) },
  { type: "divider", key: "divider" },
  { label: tr("auth.logout"), key: "logout", icon: () => h(LogOut, { size: 16 }) },
]);

const languageOptions = [
  { label: "简体中文", key: "zh-CN" },
  { label: "English", key: "en-US" },
];

async function logout() {
  await store.logout();
  await router.replace("/login");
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

const themes = computed<Array<{ value: ThemeMode; label: string }>>(() => [
  { value: "light", label: tr("theme.light") },
  { value: "dark", label: tr("theme.dark") },
  { value: "system", label: tr("theme.system") },
]);
</script>

<template>
  <NLayout has-sider class="h-screen">
    <NLayoutSider
      bordered
      collapsing
      collapse-mode="width"
      :width="240"
      :collapsed-width="64"
      :collapsed="collapsed"
      show-trigger="bar"
      :native-scrollbar="false"
      @update:collapsed="setCollapsed"
    >
      <div class="flex h-14 items-center gap-2 px-4" :class="collapsed && 'justify-center px-0'">
        <span class="flex size-8 items-center justify-center rounded-lg bg-brand text-sm font-bold text-white shadow">F</span>
        <div v-if="!collapsed" class="flex flex-col leading-tight">
          <span class="text-sm font-semibold text-app-text">Forge Admin</span>
          <span class="text-[10px] uppercase tracking-widest text-app-muted">soybean</span>
        </div>
      </div>
      <NMenu
        :options="menuOptions"
        :value="activePath"
        :collapsed="collapsed"
        :collapsed-width="64"
        :collapsed-icon-size="20"
        :indent="18"
        @update:value="(key: string) => !key.startsWith('dir:') && navigate(key)"
      />
    </NLayoutSider>

    <NLayout class="min-w-0">
      <NLayoutHeader bordered style="height: 56px; display: flex; align-items: center; gap: 8px; padding: 0 16px">
        <NBreadcrumb>
          <NBreadcrumbItem @click="navigate(store.home.value)">
            <span class="flex items-center gap-1"><Home class="size-3.5" /> {{ tr("layout.home") }}</span>
          </NBreadcrumbItem>
          <NBreadcrumbItem v-for="(item, index) in trail" :key="`${item}-${index}`">
            <span :class="index === trail.length - 1 ? 'font-medium text-app-text' : ''">{{ item }}</span>
          </NBreadcrumbItem>
        </NBreadcrumb>
        <div class="ml-auto flex items-center gap-1">
          <NButton quaternary size="small" class="!hidden sm:!inline-flex" @click="commandOpen = true">
            <template #icon><Search class="size-4" /></template>
            {{ tr("common.search") }}
            <NTag size="tiny" :bordered="false" class="ml-1">Ctrl K</NTag>
          </NButton>
          <NPopover trigger="click" placement="bottom" @update:show="(show: boolean) => show && loadNotifications()">
            <template #trigger>
              <NBadge :value="unread" :max="9" :show="unread > 0">
                <NButton quaternary circle><Bell class="size-4" /></NButton>
              </NBadge>
            </template>
            <div class="w-80">
              <div class="flex items-center justify-between border-b px-2 pb-2">
                <span class="text-sm font-medium">{{ tr("layout.notifications") }}</span>
                <NButton text type="primary" size="tiny" :disabled="!unread" @click="markAllRead">{{ tr("notifications.markAllRead") }}</NButton>
              </div>
              <div class="max-h-80 overflow-y-auto">
                <button
                  v-for="row in notifications"
                  :key="row.id"
                  type="button"
                  class="block w-full border-b px-2 py-2 text-left last:border-0 hover:bg-app-bg"
                  :class="row.read_at_unix ? 'opacity-60' : ''"
                  @click="openNotification(row)"
                >
                  <div class="flex items-center justify-between gap-2">
                    <span class="text-sm font-medium">{{ row.title }}</span>
                    <span class="text-[10px] text-app-muted">{{ timeAgo(row.created_at_unix, locale) }}</span>
                  </div>
                  <p class="mt-0.5 text-xs text-app-muted">{{ row.body }}</p>
                </button>
                <p v-if="!notifications.length" class="px-2 py-8 text-center text-sm text-app-muted">{{ tr("notifications.empty") }}</p>
              </div>
            </div>
          </NPopover>
          <NButton quaternary circle @click="store.setThemeMode(dark ? 'light' : 'dark')">
            <template #icon><Sun v-if="dark" class="size-4" /><Moon v-else class="size-4" /></template>
          </NButton>
          <NButton quaternary circle @click="settingsOpen = true"><template #icon><Settings2 class="size-4" /></template></NButton>
          <NDropdown :options="languageOptions" @select="(key: string) => store.setLocale(key as 'zh-CN' | 'en-US')">
            <NButton quaternary circle><template #icon><Languages class="size-4" /></template></NButton>
          </NDropdown>
          <NDropdown
            :options="userOptions"
            @select="(key: string) => (key === 'profile' ? navigate('/profile') : key === 'logout' ? logout() : null)"
          >
            <button type="button" class="ml-1 flex items-center gap-2 rounded-full px-1.5 py-1 hover:bg-app-bg">
              <NAvatar round size="small" color="#18a058">{{ (identity?.username ?? "U").slice(0, 1).toUpperCase() }}</NAvatar>
              <span class="hidden text-sm font-medium sm:inline">{{ identity?.username }}</span>
            </button>
          </NDropdown>
        </div>
      </NLayoutHeader>

      <div class="flex items-center gap-1 overflow-x-auto border-b bg-app-card px-2 py-1.5">
        <button
          v-for="tab in tabs"
          :key="tab.path"
          type="button"
          class="flex shrink-0 items-center gap-1 rounded-md border px-2.5 py-1 text-xs transition-colors"
          :class="tab.path === activePath ? 'border-app-border bg-app-bg font-medium text-app-text' : 'border-transparent text-app-muted hover:bg-app-bg'"
          @click="navigate(tab.path)"
        >
          {{ tab.title }}
          <X v-if="tab.closable" class="size-3 cursor-pointer" @click.stop="closeTab(tab.path)" />
        </button>
        <NDropdown
          v-if="tabs.length"
          :options="[
            { label: tr('common.closeOthers'), key: 'others' },
            { label: tr('common.closeAll'), key: 'all' },
          ]"
          @select="(key: string) => (key === 'others' ? closeOthers(activePath) : closeAll())"
        >
          <NButton quaternary circle size="tiny"><template #icon><ChevronDown class="size-3" /></template></NButton>
        </NDropdown>
      </div>

      <NLayoutContent style="height: calc(100vh - 56px - 40px); overflow: auto" :native-scrollbar="false">
        <div class="p-4">
          <template v-if="tabs.length">
            <div v-for="tab in tabs" v-show="tab.path === activePath" :key="tab.path">
              <Suspense>
                <component :is="registry[tab.componentKey]" v-if="registry[tab.componentKey]" />
                <p v-else class="py-24 text-center text-sm text-app-muted">{{ tr("common.unknownPage") }} {{ tab.componentKey }}</p>
                <template #fallback>
                  <div class="flex justify-center py-24"><span class="size-6 animate-spin rounded-full border-2 border-brand border-t-transparent" /></div>
                </template>
              </Suspense>
            </div>
          </template>
          <div v-else class="flex justify-center py-24"><span class="size-6 animate-spin rounded-full border-2 border-brand border-t-transparent" /></div>
        </div>
      </NLayoutContent>
    </NLayout>

    <NDrawer v-model:show="settingsOpen" :width="320">
      <NDrawerContent :title="tr('theme.title')" closable>
        <div class="space-y-5">
          <div>
            <p class="mb-2 text-sm font-medium">{{ tr("theme.mode") }}</p>
            <NRadioGroup :value="themeMode" @update:value="(value: ThemeMode) => store.setThemeMode(value)">
              <NRadioButton v-for="mode in themes" :key="mode.value" :value="mode.value">{{ mode.label }}</NRadioButton>
            </NRadioGroup>
          </div>
          <div>
            <p class="mb-2 text-sm font-medium">{{ tr("layout.language") }}</p>
            <div class="flex gap-2">
              <NButton :type="locale === 'zh-CN' ? 'primary' : 'default'" size="small" @click="store.setLocale('zh-CN')">简体中文</NButton>
              <NButton :type="locale === 'en-US' ? 'primary' : 'default'" size="small" @click="store.setLocale('en-US')">English</NButton>
            </div>
          </div>
        </div>
      </NDrawerContent>
    </NDrawer>

    <NModal v-model:show="commandOpen" preset="card" class="max-w-xl" :bordered="false" :title="tr('common.search')">
      <NInput v-model:value="commandQuery" :placeholder="tr('common.searchPlaceholder')" autofocus />
      <div class="mt-3 max-h-80 overflow-y-auto">
        <button
          v-for="item in commandItems"
          :key="item.path"
          type="button"
          class="flex w-full items-center justify-between rounded-md px-3 py-2 text-left text-sm hover:bg-app-bg"
          @click="runCommand(item.path)"
        >
          <span class="flex items-center gap-2"><NTag size="tiny" :bordered="false">{{ item.hint }}</NTag>{{ item.title }}</span>
          <code class="text-xs text-app-muted">{{ item.path }}</code>
        </button>
      </div>
    </NModal>
  </NLayout>
</template>
