import zh, { type Dict } from "@/core/platform/i18n/zh-CN";
import en from "@/core/platform/i18n/en-US";
import { LOCALES, isLocale, type Locale } from "@/core/platform/types";

export type { Dict };
export { zh, en };

export const dictionaries: Record<Locale, Dict> = {
  "zh-CN": zh,
  "en-US": en,
};

export const LOCALE_STORAGE_KEY = "forge_locale";

export function detectLocale(storage?: Pick<Storage, "getItem">): Locale {
  try {
    const saved = storage?.getItem(LOCALE_STORAGE_KEY);
    if (isLocale(saved)) return saved;
  } catch {
    /* private mode */
  }
  if (typeof navigator !== "undefined") {
    const lang = (navigator.language || "").toLowerCase();
    if (lang.startsWith("en")) return "en-US";
  }
  return "zh-CN";
}

function lookup(dict: unknown, key: string): unknown {
  return key.split(".").reduce<unknown>((node, part) => {
    if (node && typeof node === "object" && part in (node as Record<string, unknown>)) {
      return (node as Record<string, unknown>)[part];
    }
    return undefined;
  }, dict);
}

function interpolate(text: string, vars?: Record<string, string | number>): string {
  if (!vars) return text;
  return text.replace(/\{\{(\w+)\}\}/g, (_, name: string) => {
    const value = vars[name];
    return value === undefined ? `{{${name}}}` : String(value);
  });
}

/**
 * Resolve a dotted key for a locale. Order: locale → zh-CN → fallback → key.
 * Menu `title_i18n` maps use `resolveI18n` below.
 */
export function translate(
  locale: Locale,
  key: string,
  vars?: Record<string, string | number>,
  fallback?: string,
): string {
  const primary = lookup(dictionaries[locale], key);
  const base = lookup(dictionaries["zh-CN"], key);
  const value = typeof primary === "string" ? primary : typeof base === "string" ? base : fallback;
  if (typeof value !== "string") return key;
  return interpolate(value, vars);
}

export type Translator = (key: string, vars?: Record<string, string | number>) => string;

export function createTranslator(locale: Locale): Translator {
  return (key, vars) => translate(locale, key, vars);
}

/** Menu/dict i18n maps: active language → zh-CN → plain fallback. */
export function resolveI18n(
  map: Record<string, string> | null | undefined,
  fallback: string,
  locale: Locale,
): string {
  return map?.[locale] ?? map?.["zh-CN"] ?? fallback;
}

export function localeLabel(locale: Locale): string {
  return locale === "en-US" ? "English" : "简体中文";
}

export function persistLocale(locale: Locale, storage?: Pick<Storage, "setItem">) {
  try {
    storage?.setItem(LOCALE_STORAGE_KEY, locale);
  } catch {
    /* private mode */
  }
}

export { LOCALES, isLocale };
export type { Locale };
