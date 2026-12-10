import type { I18nProvider } from "@refinedev/core";
import i18n from "@/core/i18n";

/** Refine talks to i18next through this adapter (translate/changeLocale/getLocale). */
export const refineI18nProvider: I18nProvider = {
  translate: (key, options, defaultMessage) =>
    i18n.t(key, { ...(options ?? {}), defaultValue: defaultMessage }) as string,
  changeLocale: (locale) => i18n.changeLanguage(locale),
  getLocale: () => i18n.language,
};
