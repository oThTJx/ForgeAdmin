import {
  detectLocale,
  fetchMenuTree,
  flattenMenus,
  hasPermission,
  isLocale,
  persistLocale,
  prefersDark,
  resolveI18n,
  toNavTree,
  translate,
  type Identity,
  type Locale,
  type LoginVars,
  type MenuItem,
  type MenuNode,
  type NavNode,
} from "@forge/admin-core";
import { computed, reactive } from "vue";
import { authApi, client, setApiLocale } from "./forge-client";

export type ThemeMode = "light" | "dark" | "system";

const THEME_KEY = "forge_theme_vue";

type State = {
  locale: Locale;
  identity: Identity | null | undefined;
  tree: MenuNode[] | null;
  themeMode: ThemeMode;
  systemDark: boolean;
  initialized: boolean;
};

const state = reactive<State>({
  locale: detectLocale(localStorage),
  identity: undefined,
  tree: null,
  themeMode: (() => {
    const value = localStorage.getItem(THEME_KEY);
    return value === "dark" || value === "system" ? value : "light";
  })(),
  systemDark: prefersDark(),
  initialized: false,
});

let knownKeys: (key: string) => boolean = () => true;
let initPromise: Promise<void> | null = null;

export function setKnownKeys(predicate: (key: string) => boolean) {
  knownKeys = predicate;
}

export const isDark = computed(
  () => state.themeMode === "dark" || (state.themeMode === "system" && state.systemDark),
);

export const flat = computed<MenuItem[] | null>(() =>
  state.tree ? flattenMenus(state.tree, { locale: state.locale, isKnown: knownKeys }) : null,
);

export const nav = computed<NavNode[]>(() =>
  state.tree ? toNavTree(state.tree, state.locale, knownKeys) : [],
);

export const home = computed(() => flat.value?.[0]?.path ?? "/dashboard");

export const booting = computed(
  () => state.identity === undefined || (Boolean(state.identity) && state.tree === null),
);

export const permissions = computed(() => state.identity?.permissions ?? []);

export function tr(key: string, vars?: Record<string, string | number>): string {
  return translate(state.locale, key, vars);
}

export function titleOf(map: Record<string, string> | null | undefined, fallback: string) {
  return resolveI18n(map, fallback, state.locale);
}

export function can(prefix: string, action: string) {
  return hasPermission(permissions.value, prefix, action);
}

function applyTheme() {
  const dark = isDark.value;
  document.documentElement.classList.toggle("dark", dark);
  document.documentElement.style.colorScheme = dark ? "dark" : "light";
}

function applyLocale(next: Locale) {
  if (!isLocale(next)) return;
  persistLocale(next, localStorage);
  setApiLocale(next);
  state.locale = next;
}

async function reloadMenus() {
  try {
    state.tree = await fetchMenuTree(client);
  } catch {
    state.tree = [];
  }
}

async function init() {
  if (initPromise) return initPromise;
  initPromise = (async () => {
    window.addEventListener("forge:unauthorized", () => {
      state.identity = null;
      state.tree = null;
    });
    if (window.matchMedia) {
      const media = window.matchMedia("(prefers-color-scheme: dark)");
      state.systemDark = media.matches;
      media.addEventListener("change", (event) => {
        state.systemDark = event.matches;
        applyTheme();
      });
    }
    applyTheme();
    try {
      const me = await authApi.me();
      state.identity = me;
      if (isLocale(me.locale)) applyLocale(me.locale);
      await reloadMenus();
    } catch {
      state.identity = null;
    }
    state.initialized = true;
  })();
  return initPromise;
}

async function login(vars: LoginVars) {
  await authApi.login(vars);
  const me = await authApi.me(true);
  state.identity = me;
  if (isLocale(me.locale)) applyLocale(me.locale);
  await reloadMenus();
}

async function logout() {
  await authApi.logout();
  state.identity = null;
  state.tree = null;
}

async function setLocale(next: Locale) {
  applyLocale(next);
  try {
    await authApi.setLocale(next);
  } catch {
    /* preference applies locally */
  }
}

function setThemeMode(mode: ThemeMode) {
  state.themeMode = mode;
  localStorage.setItem(THEME_KEY, mode);
  applyTheme();
}

export const store = {
  state,
  isDark,
  flat,
  nav,
  home,
  booting,
  permissions,
  tr,
  titleOf,
  can,
  init,
  login,
  logout,
  setLocale,
  setThemeMode,
  reloadMenus,
};
