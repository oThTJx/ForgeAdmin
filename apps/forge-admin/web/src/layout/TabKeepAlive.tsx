import { Spin } from "antd";
import { Suspense } from "react";
import { useTranslation } from "react-i18next";
import { Navigate } from "react-router";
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
      <div style={{ padding: 48 }}>
        <Spin tip={t("common.loadMenu")} />
      </div>
    );
  }

  if (!tabs.length) {
    return <Navigate to={flat[0]?.path || "/dashboard"} replace />;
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
                <div style={{ padding: 48 }}>
                  <Spin tip={t("common.loadPage")} />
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
