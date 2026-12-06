/* eslint-disable react-refresh/only-export-components */
import { prefersDark } from "@/admin";
import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useState,
  type ReactNode,
} from "react";

export type ThemeMode = "light" | "dark" | "system";
export type NavMode = "side" | "top" | "mix";
/** Classic = dark navy sidebar (FastAPI Admin style); minimal = light/canvas sidebar. */
export type SidebarScheme = "classic" | "minimal";
export type ContentWidth = "fluid" | "fixed";

/** Appearance + chrome preferences for the admin shell. */
export type ShellSettings = {
  mode: ThemeMode;
  primary: string;
  compact: boolean;
  nav: NavMode;
  sidebarScheme: SidebarScheme;
  showTabs: boolean;
  contentWidth: ContentWidth;
  watermark: boolean;
};

/** @deprecated Prefer ShellSettings — kept as an alias for existing imports. */
export type ThemeSettings = ShellSettings;

type ThemeCtx = {
  settings: ShellSettings;
  effectiveDark: boolean;
  locked: boolean;
  update: (patch: Partial<ShellSettings>) => void;
  reset: () => void;
  lock: () => void;
  unlock: () => void;
};

const LEGACY_STORAGE_KEY = "forge_theme";
const STORAGE_KEY = "forge_shell";

/** Warm ember — the product accent used for selection, focus, and primary action. */
export const DEFAULT_PRIMARY = "#c45d2f";

const LEGACY_PRIMARIES = new Set([
  "#1677ff",
  "#0958d9",
  "#1677FF",
  "#0958D9",
  "#4f6bff",
  "#4F6BFF",
]);

const DEFAULT_SETTINGS: ShellSettings = {
  mode: "light",
  primary: DEFAULT_PRIMARY,
  compact: false,
  nav: "side",
  sidebarScheme: "classic",
  showTabs: true,
  contentWidth: "fluid",
  watermark: false,
};

const Ctx = createContext<ThemeCtx>({
  settings: DEFAULT_SETTINGS,
  effectiveDark: false,
  locked: false,
  update: () => {},
  reset: () => {},
  lock: () => {},
  unlock: () => {},
});

function normalizePrimary(value: unknown): string {
  if (typeof value !== "string" || !value.trim()) return DEFAULT_PRIMARY;
  const next = value.trim().toLowerCase();
  if (LEGACY_PRIMARIES.has(next) || LEGACY_PRIMARIES.has(value.trim())) {
    return DEFAULT_PRIMARY;
  }
  return value.trim();
}

function parseSettings(raw: string | null): ShellSettings {
  if (!raw) return DEFAULT_SETTINGS;
  try {
    const parsed = JSON.parse(raw) as Partial<ShellSettings>;
    return {
      mode: parsed.mode === "dark" || parsed.mode === "system" ? parsed.mode : "light",
      primary: normalizePrimary(parsed.primary),
      compact: Boolean(parsed.compact),
      nav: parsed.nav === "top" || parsed.nav === "mix" ? parsed.nav : "side",
      sidebarScheme: parsed.sidebarScheme === "minimal" ? "minimal" : "classic",
      showTabs: parsed.showTabs !== false,
      contentWidth: parsed.contentWidth === "fixed" ? "fixed" : "fluid",
      watermark: Boolean(parsed.watermark),
    };
  } catch {
    return DEFAULT_SETTINGS;
  }
}

function loadSettings(): ShellSettings {
  try {
    const shell = localStorage.getItem(STORAGE_KEY);
    if (shell) return parseSettings(shell);
    const legacy = localStorage.getItem(LEGACY_STORAGE_KEY);
    if (legacy) {
      const migrated = parseSettings(legacy);
      localStorage.setItem(STORAGE_KEY, JSON.stringify(migrated));
      return migrated;
    }
  } catch {
    /* private mode */
  }
  return DEFAULT_SETTINGS;
}

function persistSettings(next: ShellSettings) {
  try {
    localStorage.setItem(STORAGE_KEY, JSON.stringify(next));
    localStorage.removeItem(LEGACY_STORAGE_KEY);
  } catch {
    /* private mode */
  }
}

export function ThemeProvider({ children }: { children: ReactNode }) {
  const [settings, setSettings] = useState<ShellSettings>(loadSettings);
  const [systemDark, setSystemDark] = useState(prefersDark);
  const [locked, setLocked] = useState(false);

  useEffect(() => {
    if (typeof window === "undefined" || !window.matchMedia) return;
    const media = window.matchMedia("(prefers-color-scheme: dark)");
    const listener = (event: MediaQueryListEvent) => setSystemDark(event.matches);
    setSystemDark(media.matches);
    media.addEventListener("change", listener);
    return () => media.removeEventListener("change", listener);
  }, []);

  const effectiveDark =
    settings.mode === "dark" || (settings.mode === "system" && systemDark);

  useEffect(() => {
    document.documentElement.dataset.theme = effectiveDark ? "dark" : "light";
    document.documentElement.dataset.sider = settings.sidebarScheme;
    document.documentElement.dataset.contentWidth = settings.contentWidth;
    document.documentElement.style.colorScheme = effectiveDark ? "dark" : "light";
  }, [effectiveDark, settings.contentWidth, settings.sidebarScheme]);

  const update = useCallback((patch: Partial<ShellSettings>) => {
    setSettings((previous) => {
      const next = { ...previous, ...patch };
      persistSettings(next);
      return next;
    });
  }, []);

  const reset = useCallback(() => {
    setSettings(DEFAULT_SETTINGS);
    try {
      localStorage.removeItem(STORAGE_KEY);
      localStorage.removeItem(LEGACY_STORAGE_KEY);
    } catch {
      /* private mode */
    }
  }, []);

  const lock = useCallback(() => setLocked(true), []);
  const unlock = useCallback(() => setLocked(false), []);

  const value = useMemo(
    () => ({ settings, effectiveDark, locked, update, reset, lock, unlock }),
    [settings, effectiveDark, locked, update, reset, lock, unlock],
  );

  return <Ctx.Provider value={value}>{children}</Ctx.Provider>;
}

export function useThemeSettings() {
  return useContext(Ctx);
}

/** Alias for the expanded shell settings API. */
export const useShellSettings = useThemeSettings;
