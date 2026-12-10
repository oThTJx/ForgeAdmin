import { detectLocale as detectCoreLocale, dictionaries, persistLocale, resolveI18n as resolveCoreI18n } from "@/core/platform/i18n";
import { isLocale, type Locale } from "@/core/platform/types";
import i18n from "i18next";
import { initReactI18next } from "react-i18next";

export const SUPPORTED = ["zh-CN", "en-US"] as const;
export type { Locale };
export { isLocale };

export function detectLocale(): Locale {
  return detectCoreLocale(localStorage);
}

void i18n.use(initReactI18next).init({
  resources: {
    "zh-CN": { translation: dictionaries["zh-CN"] },
    "en-US": { translation: dictionaries["en-US"] },
  },
  lng: detectLocale(),
  fallbackLng: "zh-CN",
  interpolation: { escapeValue: false },
});

/** Pick `map[locale]`, then zh-CN, then the fallback column. */
export function resolveI18n(
  map: Record<string, string> | null | undefined,
  fallback: string,
): string {
  return resolveCoreI18n(map, fallback, i18n.language as Locale);
}

export async function applyLocale(locale: Locale, persist = true) {
  if (persist) persistLocale(locale, localStorage);
  await i18n.changeLanguage(locale);
}

export const setLocale = (locale: Locale) => applyLocale(locale, true);

export default i18n;
