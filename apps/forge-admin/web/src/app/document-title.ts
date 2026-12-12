import { useEffect } from "react";
import { useLocation } from "react-router";
import { useTranslation } from "react-i18next";
import { resolveI18n } from "@/core/i18n";
import { useMenus } from "@/runtime/menu-context";

const APP_TITLE = "Forge Admin";

/**
 * Sets `document.title` from the active menu `title_i18n` (fallback: path segment).
 * Replaces Refine `DocumentTitleHandler` (no more stripping the word "Refine").
 * Unread count prefixes the title when the operator has inbox unread.
 */
export function useDocumentTitle() {
  const location = useLocation();
  const { flat, unreadCount } = useMenus();
  const { t, i18n } = useTranslation();

  useEffect(() => {
    const unreadPrefix =
      unreadCount > 0 ? `(${unreadCount > 99 ? "99+" : unreadCount}) ` : "";
    if (location.pathname === "/login") {
      document.title = t("auth.documentTitle", { defaultValue: APP_TITLE });
      return;
    }
    if (location.pathname === "/profile") {
      document.title = `${unreadPrefix}${t("layout.profile")} · ${APP_TITLE}`;
      return;
    }
    const item =
      flat?.find((m) => m.path === location.pathname) ??
      flat?.find((m) => m.path.split("?")[0] === location.pathname);
    if (item) {
      const label = resolveI18n(item.titleI18n, item.title);
      document.title = label
        ? `${unreadPrefix}${label} · ${APP_TITLE}`
        : `${unreadPrefix}${APP_TITLE}`.trim() || APP_TITLE;
      return;
    }
    document.title = `${unreadPrefix}${APP_TITLE}`.trim() || APP_TITLE;
  }, [flat, i18n.language, location.pathname, t, unreadCount]);
}

/** Mount-only wrapper for the router tree outside MenuProvider (no-op title). */
export function DocumentTitleEffect() {
  useDocumentTitle();
  return null;
}
