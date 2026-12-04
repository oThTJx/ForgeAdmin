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

export type ThemeSettings = {
  mode: ThemeMode;
  primary: string;
  compact: boolean;
  nav: NavMode;
};

type ThemeCtx = {
  settings: ThemeSettings;
  effectiveDark: boolean;
  update: (patch: Partial<ThemeSettings>) => void;
  reset: () => void;
};

const STORAGE_KEY = "forge_theme";

const DEFAULT_SETTINGS: ThemeSettings = {
  mode: "light",
  primary: "#0958d9",
  compact: false,
  nav: "side",
};

const Ctx = createContext<ThemeCtx>({
  settings: DEFAULT_SETTINGS,
  effectiveDark: false,
  update: () => {},
  reset: () => {},
});

function loadSettings(): ThemeSettings {
  try {
    const raw = localStorage.getItem(STORAGE_KEY);
    if (!raw) return DEFAULT_SETTINGS;
    const parsed = JSON.parse(raw) as Partial<ThemeSettings>;
    return {
      mode: parsed.mode === "dark" || parsed.mode === "system" ? parsed.mode : "light",
      primary:
        typeof parsed.primary === "string" && parsed.primary !== "#1677ff"
          ? parsed.primary
          : DEFAULT_SETTINGS.primary,
      compact: Boolean(parsed.compact),
      nav: parsed.nav === "top" || parsed.nav === "mix" ? parsed.nav : "side",
    };
  } catch {
    return DEFAULT_SETTINGS;
  }
}

export function ThemeProvider({ children }: { children: ReactNode }) {
  const [settings, setSettings] = useState<ThemeSettings>(loadSettings);
  const [systemDark, setSystemDark] = useState(prefersDark);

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
    document.documentElement.style.colorScheme = effectiveDark ? "dark" : "light";
  }, [effectiveDark]);

  const update = useCallback((patch: Partial<ThemeSettings>) => {
    setSettings((previous) => {
      const next = { ...previous, ...patch };
      try {
        localStorage.setItem(STORAGE_KEY, JSON.stringify(next));
      } catch {
        /* private mode */
      }
      return next;
    });
  }, []);

  const reset = useCallback(() => {
    setSettings(DEFAULT_SETTINGS);
    try {
      localStorage.removeItem(STORAGE_KEY);
    } catch {
      /* private mode */
    }
  }, []);

  const value = useMemo(
    () => ({ settings, effectiveDark, update, reset }),
    [settings, effectiveDark, update, reset],
  );

  return <Ctx.Provider value={value}>{children}</Ctx.Provider>;
}

export function useThemeSettings() {
  return useContext(Ctx);
}
