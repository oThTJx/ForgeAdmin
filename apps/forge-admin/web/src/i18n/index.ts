import i18n from "i18next";
import { initReactI18next } from "react-i18next";
import en from "./locales/en-US";
import zh from "./locales/zh-CN";

export const SUPPORTED = ["zh-CN", "en-US"] as const;
export type Locale = (typeof SUPPORTED)[number];

export function isLocale(value: unknown): value is Locale {
  return value === "zh-CN" || value === "en-US";
}

export function detectLocale(): Locale {
  const stored = localStorage.getItem("forge_locale");
  if (isLocale(stored)) return stored;
  return (navigator.language || "").toLowerCase().startsWith("zh")
    ? "zh-CN"
    : "en-US";
}

void i18n.use(initReactI18next).init({
  resources: { "zh-CN": { translation: zh }, "en-US": { translation: en } },
  lng: detectLocale(),
  fallbackLng: "zh-CN",
  interpolation: { escapeValue: false },
});

/** Pick `map[locale]`, then zh-CN, then the fallback column. */
export function resolveI18n(
  map: Record<string, string> | null | undefined,
  fallback: string,
): string {
  if (!map) return fallback;
  return map[i18n.language] ?? map["zh-CN"] ?? fallback;
}

export async function applyLocale(locale: Locale, persist = true) {
  if (persist) localStorage.setItem("forge_locale", locale);
  await i18n.changeLanguage(locale);
}

export const setLocale = (locale: Locale) => applyLocale(locale, true);

export default i18n;
