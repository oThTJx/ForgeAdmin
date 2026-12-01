import { Spin } from "antd";
import { Suspense } from "react";
import { useTranslation } from "react-i18next";
import { useMenus } from "../menu-context";
import { componentRegistry } from "../plugins/registry";
import { useTabs } from "../tab-context";

/** Keep opened tab pages mounted; hide inactive ones (admin multi-tab cache). */
export function TabKeepAlive() {
  const { flat } = useMenus();
  const { tabs, active } = useTabs();
  const { t } = useTranslation();

  if (flat === null) {
    return (
      <div style={{ padding: 48, textAlign: "center" }}>
        <Spin size="large" />
        <div style={{ marginTop: 12, color: "rgba(0,0,0,0.45)" }}>{t("common.loadMenu")}</div>
      </div>
    );
  }

  // The tab provider adds the current location after menus resolve; redirecting
  // here would race direct URL loads back to the home tab.
  if (!tabs.length) {
    return (
      <div style={{ padding: 48, textAlign: "center" }}>
        <Spin size="large" />
      </div>
    );
  }

  return (
    <div className="fa-tab-panes">
      {tabs.map((tab) => {
        const Comp = componentRegistry[tab.component_key];
        if (!Comp) {
          return (
            <div
              key={tab.path}
              style={{ display: tab.path === active ? "block" : "none" }}
            >
              {t("common.unknownPage")}
              {tab.component_key}
            </div>
          );
        }
        return (
          <div
            key={tab.path}
            className="fa-tab-pane"
            style={{ display: tab.path === active ? "block" : "none" }}
          >
            {/* Per-pane Suspense so a pending lazy page never unmounts other tabs. */}
            <Suspense
              fallback={
                <div style={{ padding: 48, textAlign: "center" }}>
                  <Spin size="large" />
                  <div style={{ marginTop: 12, color: "rgba(0,0,0,0.45)" }}>{t("common.loadPage")}</div>
                </div>
              }
            >
              <Comp />
            </Suspense>
          </div>
        );
      })}
    </div>
  );
}
