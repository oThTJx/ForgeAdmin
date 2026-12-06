import { Button, Spin } from "antd";
import { Suspense } from "react";
import { useTranslation } from "react-i18next";
import { useMenus } from "../menu-context";
import { componentRegistry } from "../registry";
import { useTabs } from "../tab-context";

/** Keep opened tab pages mounted; hide inactive ones (admin multi-tab cache). */
export function TabKeepAlive() {
  const { flat, error, loading, reload } = useMenus();
  const { tabs, active, remountKeys } = useTabs();
  const { t } = useTranslation();

  if (error) {
    return (
      <div className="fa-state-page">
        <div className="fa-state-panel" role="alert">
          <h1>{t("states.menuErrorTitle")}</h1>
          <p>{t("states.menuErrorBody")}</p>
          <Button type="primary" onClick={() => void reload()}>
            {t("states.retry")}
          </Button>
        </div>
      </div>
    );
  }

  if (flat === null || loading) {
    return (
      <div className="fa-state-page" aria-busy="true">
        <div className="fa-state-panel">
          <Spin size="large" />
          <div style={{ marginTop: 12, color: "var(--fa-text-2)" }}>{t("common.loadMenu")}</div>
        </div>
      </div>
    );
  }

  if (!tabs.length) {
    return (
      <div className="fa-state-page">
        <div className="fa-state-panel" role="status">
          <h1>{t("states.noMenuTitle")}</h1>
          <p>{t("states.noMenuBody")}</p>
        </div>
      </div>
    );
  }

  return (
    <div className="fa-tab-panes">
      {tabs.map((tab) => {
        const Comp = componentRegistry[tab.component_key];
        const remount = remountKeys[tab.path] ?? 0;
        const isActive = tab.path === active;
        const bindPane = (node: HTMLDivElement | null) => {
          if (!node) return;
          if (isActive) {
            node.removeAttribute("inert");
            node.removeAttribute("aria-hidden");
            node.removeAttribute("hidden");
          } else {
            node.setAttribute("inert", "");
            node.setAttribute("aria-hidden", "true");
            node.setAttribute("hidden", "");
          }
        };

        if (!Comp) {
          return (
            <div
              key={`${tab.path}:${remount}`}
              ref={bindPane}
              className="fa-tab-pane"
              style={{ display: isActive ? "block" : "none" }}
            >
              <div className="fa-state-page">
                <div className="fa-state-panel" role="alert">
                  <h1>{t("states.unknownPageTitle")}</h1>
                  <p>
                    {t("states.unknownPageBody", { key: tab.component_key })}
                  </p>
                  <code style={{ color: "var(--fa-text-2)" }}>{tab.component_key}</code>
                </div>
              </div>
            </div>
          );
        }
        return (
          <div
            key={tab.path}
            ref={bindPane}
            className="fa-tab-pane"
            style={{ display: isActive ? "block" : "none" }}
          >
            <Suspense
              fallback={
                <div style={{ padding: 48, textAlign: "center" }}>
                  <Spin size="large" />
                  <div style={{ marginTop: 12, color: "var(--fa-text-2)" }}>{t("common.loadPage")}</div>
                </div>
              }
            >
              <Comp key={`${tab.path}:${remount}`} />
            </Suspense>
          </div>
        );
      })}
    </div>
  );
}
