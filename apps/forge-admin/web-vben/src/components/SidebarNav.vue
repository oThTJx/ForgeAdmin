<script setup lang="ts">
import type { NavNode } from "@forge/admin-core";
import {
  Activity,
  BookOpen,
  Boxes,
  Building2,
  ChevronDown,
  ChevronRight,
  Contact,
  Database,
  FolderOpen,
  LayoutDashboard,
  Menu as MenuIcon,
  MonitorSmartphone,
  ScrollText,
  Server,
  Settings2,
  ShieldCheck,
  User,
  Users,
  type LucideIcon,
} from "lucide-vue-next";
import { ref, watch } from "vue";
import { cn } from "../lib/utils";

defineOptions({ name: "SidebarNav" });

const props = withDefaults(
  defineProps<{
    node: NavNode;
    depth?: number;
    collapsed?: boolean;
    active: string;
  }>(),
  { depth: 0, collapsed: false },
);
const emit = defineEmits<{ navigate: [path: string] }>();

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

function containsActive(node: NavNode, path: string): boolean {
  if (node.path === path) return true;
  return (node.children ?? []).some((child) => containsActive(child, path));
}

const open = ref(containsActive(props.node, props.active));
watch(
  () => props.active,
  (path) => {
    if (containsActive(props.node, path)) open.value = true;
  },
);
const icon = icons[props.node.iconKey] ?? Boxes;
</script>

<template>
  <button
    v-if="!node.children?.length"
    type="button"
    :title="collapsed ? node.title : undefined"
    :class="
      cn(
        'flex w-full items-center gap-3 rounded-lg px-3 py-2 text-sm transition-colors',
        node.path === active
          ? 'bg-sidebar-accent font-medium text-foreground'
          : 'text-sidebar-foreground hover:bg-sidebar-accent/60 hover:text-foreground',
        collapsed && 'justify-center px-2',
      )
    "
    :style="{ paddingLeft: collapsed ? undefined : `${12 + depth * 12}px` }"
    @click="node.path && emit('navigate', node.path)"
  >
    <component :is="icon" class="size-4 shrink-0" />
    <span v-if="!collapsed" class="truncate">{{ node.title }}</span>
  </button>
  <div v-else class="space-y-0.5">
    <button
      type="button"
      :title="collapsed ? node.title : undefined"
      :class="
        cn(
          'flex w-full items-center gap-3 rounded-lg px-3 py-2 text-sm text-sidebar-foreground transition-colors hover:bg-sidebar-accent/60 hover:text-foreground',
          collapsed && 'justify-center px-2',
        )
      "
      @click="open = !open"
    >
      <component :is="icon" class="size-4 shrink-0" />
      <template v-if="!collapsed">
        <span class="flex-1 truncate text-left">{{ node.title }}</span>
        <ChevronDown v-if="open" class="size-4 opacity-60" />
        <ChevronRight v-else class="size-4 opacity-60" />
      </template>
    </button>
    <div v-if="open && !collapsed" class="space-y-0.5">
      <SidebarNav
        v-for="child in node.children"
        :key="child.key"
        :node="child"
        :depth="depth + 1"
        :active="active"
        @navigate="(path: string) => emit('navigate', path)"
      />
    </div>
  </div>
</template>
