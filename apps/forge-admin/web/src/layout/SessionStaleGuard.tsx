import { App } from "antd";
import { useEffect, useRef } from "react";
import { useTranslation } from "react-i18next";
import {
  bumpSessionGeneration,
  readSessionGeneration,
  subscribeSessionGeneration,
} from "@/core/auth/session-generation";

/**
 * When another tab bumps session generation (tenant/product/shell switch),
 * prompt this tab to reload so cached identity/menus stay aligned.
 */
export function SessionStaleGuard() {
  const { modal } = App.useApp();
  const { t } = useTranslation();
  const mine = useRef<string | null>(null);
  const open = useRef(false);

  useEffect(() => {
    mine.current = readSessionGeneration() ?? bumpSessionGeneration();
    return subscribeSessionGeneration((generation) => {
      if (!mine.current) {
        mine.current = generation;
        return;
      }
      if (generation === mine.current || open.current) return;
      open.current = true;
      modal.warning({
        title: t("layout.sessionStaleTitle"),
        content: t("layout.sessionStaleBody"),
        okText: t("layout.sessionStaleReload"),
        onOk: () => {
          window.location.reload();
        },
        afterClose: () => {
          open.current = false;
        },
      });
    });
  }, [modal, t]);

  return null;
}
