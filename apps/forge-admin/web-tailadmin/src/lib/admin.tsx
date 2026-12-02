/* eslint-disable react-refresh/only-export-components */
import {
  createTranslator,
  detectLocale,
  fetchMenuTree,
  flattenMenus,
  hasPermission,
  isLocale,
  persistLocale,
  prefersDark,
  toNavTree,
  type Identity,
  type Locale,
  type LoginVars,
  type MenuItem,
  type MenuNode,
  type NavNode,
} from "@forge/admin-core";
import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useState,
  type ReactNode,
} from "react";
import { authApi, setApiLocale } from "./api";
import { client } from "./api";
import { isKnownKey } from "./keys";

export type ThemeMode = "light" | "dark" | "system";

type AdminCtx = {
  locale: Locale;
  setLocale: (locale: Locale) => Promise<void>;
  tr: (key: string, vars?: Record<string, string | number>) => string;
  identity: Identity | null | undefined;
  permissions: string[];
  can: (prefix: string, action: string) => boolean;
  login: (vars: LoginVars) => Promise<void>;
  logout: () => Promise<void>;
  refreshIdentity: () => Promise<void>;
  tree: MenuNode[] | null;
  flat: MenuItem[] | null;
  nav: NavNode[];
  reloadMenus: () => Promise<void>;
  home: string;
  booting: boolean;
  themeMode: ThemeMode;
  dark: boolean;
  setThemeMode: (mode: ThemeMode) => void;
};

const Ctx = createContext<AdminCtx | null>(null);

const THEME_KEY = "forge_theme_tailadmin";

function loadTheme(): ThemeMode {
  try {
    const value = localStorage.getItem(THEME_KEY);
    return value === "dark" || value === "system" ? value : "light";
  } catch {
    return "light";
  }
}

export function AdminProvider({ children }: { children: ReactNode }) {
  const [locale, setLocaleState] = useState<Locale>(() => detectLocale(localStorage));
  const [identity, setIdentity] = useState<Identity | null | undefined>(undefined);
  const [tree, setTree] = useState<MenuNode[] | null>(null);
  const [themeMode, setThemeModeState] = useState<ThemeMode>(loadTheme);
  const [systemDark, setSystemDark] = useState(prefersDark);

  const dark = themeMode === "dark" || (themeMode === "system" && systemDark);

  useEffect(() => {
    document.documentElement.classList.toggle("dark", dark);
    document.documentElement.style.colorScheme = dark ? "dark" : "light";
  }, [dark]);

  useEffect(() => {
    if (typeof window === "undefined" || !window.matchMedia) return;
    const media = window.matchMedia("(prefers-color-scheme: dark)");
    const listener = (event: MediaQueryListEvent) => setSystemDark(event.matches);
    setSystemDark(media.matches);
    media.addEventListener("change", listener);
    return () => media.removeEventListener("change", listener);
  }, []);

  const setThemeMode = useCallback((mode: ThemeMode) => {
    setThemeModeState(mode);
    try {
      localStorage.setItem(THEME_KEY, mode);
    } catch {
      /* private mode */
    }
  }, []);

  const setLocale = useCallback(async (next: Locale) => {
    persistLocale(next, localStorage);
    setApiLocale(next);
    setLocaleState(next);
    try {
      await authApi.setLocale(next);
    } catch {
      /* preference still applies locally */
    }
  }, []);

  const applyIdentityLocale = useCallback((me: Identity) => {
    if (isLocale(me.locale) && me.locale !== locale) {
      persistLocale(me.locale, localStorage);
      setApiLocale(me.locale);
      setLocaleState(me.locale);
    }
  }, [locale]);

  useEffect(() => {
    let cancelled = false;
    void authApi
      .me()
      .then((me) => {
        if (cancelled) return;
        setIdentity(me);
        applyIdentityLocale(me);
      })
      .catch(() => {
        if (!cancelled) setIdentity(null);
      });
    return () => {
      cancelled = true;
    };
  }, [applyIdentityLocale]);

  useEffect(() => {
    const onUnauthorized = () => setIdentity(null);
    window.addEventListener("forge:unauthorized", onUnauthorized);
    return () => window.removeEventListener("forge:unauthorized", onUnauthorized);
  }, []);

  const reloadMenus = useCallback(async () => {
    try {
      setTree(await fetchMenuTree(client));
    } catch {
      setTree([]);
    }
  }, []);

  useEffect(() => {
    if (!identity) {
      setTree(null);
      return;
    }
    void reloadMenus();
  }, [identity, reloadMenus]);

  const flat = useMemo(
    () => (tree ? flattenMenus(tree, { locale, isKnown: isKnownKey }) : null),
    [tree, locale],
  );
  const nav = useMemo(() => (tree ? toNavTree(tree, locale, isKnownKey) : []), [tree, locale]);
  const home = flat?.[0]?.path || "/dashboard";
  const tr = useMemo(
    () => createTranslator(locale) as (key: string, vars?: Record<string, string | number>) => string,
    [locale],
  );

  const login = useCallback(
    async (vars: LoginVars) => {
      await authApi.login(vars);
      const me = await authApi.me(true);
      setIdentity(me);
      applyIdentityLocale(me);
      await reloadMenus();
    },
    [applyIdentityLocale, reloadMenus],
  );

  const logout = useCallback(async () => {
    await authApi.logout();
    setIdentity(null);
    setTree(null);
  }, []);

  const refreshIdentity = useCallback(async () => {
    try {
      const me = await authApi.me(true);
      setIdentity(me);
    } catch {
      setIdentity(null);
    }
  }, []);

  const permissions = useMemo(() => identity?.permissions ?? [], [identity]);
  const can = useCallback(
    (prefix: string, action: string) => hasPermission(permissions, prefix, action),
    [permissions],
  );

  const booting = identity === undefined || (Boolean(identity) && tree === null);

  const value = useMemo<AdminCtx>(
    () => ({
      locale,
      setLocale,
      tr,
      identity,
      permissions,
      can,
      login,
      logout,
      refreshIdentity,
      tree,
      flat,
      nav,
      reloadMenus,
      home,
      booting,
      themeMode,
      dark,
      setThemeMode,
    }),
    [
      locale,
      setLocale,
      tr,
      identity,
      permissions,
      can,
      login,
      logout,
      refreshIdentity,
      tree,
      flat,
      nav,
      reloadMenus,
      home,
      booting,
      themeMode,
      dark,
      setThemeMode,
    ],
  );

  return <Ctx.Provider value={value}>{children}</Ctx.Provider>;
}

export function useAdmin() {
  const ctx = useContext(Ctx);
  if (!ctx) throw new Error("useAdmin must be used inside AdminProvider");
  return ctx;
}
