import { useCallback } from "react";
import { useTranslation } from "react-i18next";
import { isLocale, translate, type Translator } from "./index";

/** Dynamic-key translator for schema-derived / permission-derived labels. */
export function useTranslator(): Translator {
  const { i18n } = useTranslation();
  const locale = isLocale(i18n.language) ? i18n.language : "zh-CN";
  return useCallback(
    (key: string, vars?: Record<string, string | number>) =>
      translate(locale, key, vars),
    [locale],
  );
}
