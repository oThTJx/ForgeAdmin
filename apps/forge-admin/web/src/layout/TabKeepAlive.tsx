import { Button } from "antd";
import {
  Activity,
  Suspense,
  memo,
  useCallback,
  useEffect,
  useMemo,
  useState,
} from "react";
import { useTranslation } from "react-i18next";
import { AdminState } from "@/ui/AdminState";
import { PageSkeleton } from "@/ui/skeletons";
import { resolveI18n } from "@/core/i18n";
import { useMenus } from "@/runtime/menu-context";
import { componentRegistry } from "@/runtime/registry";
import { pageArchetype } from "@/runtime/page-archetypes";
import { retryComponent } from "@/runtime/lazy-page";
import {
  addVisit,
  isPaneMounted,
  MAX_OPEN_TABS,
  mostRecent,
  pruneVisits,
  type TabVisits,
} from "@/runtime/tab-visits";
import {
  TabActiveContext,
  useTabActivePath,
  useTabs,
  type AppTab,
} from "@/runtime/tab-context";
import { IframePane } from "./IframePane";
import { TabErrorBoundary } from "./TabErrorBoundary";

type KeepAlivePaneProps = {
  tab: AppTab;
  active: boolean;
  remount: number;
  onRefresh: (path: string) => void;
};

const KeepAlivePane = memo(function KeepAlivePane({
  tab,
  active,
  remount,
  onRefresh,
}: KeepAlivePaneProps) {
  const { t } = useTranslation();
  const label = resolveI18n(tab.title_i18n, tab.title);
  const Comp = tab.iframe ? undefined : componentRegistry[tab.component_key];
  const retry = useCallback(() => {
    if (!Comp) return;
    retryComponent(Comp);
    onRefresh(tab.path);
  }, [Comp, onRefresh, tab.path]);
  const body = useMemo(
    () =>
      Comp ? (
        <TabErrorBoundary
          resetKey={`${tab.path}:${remount}`}
          onRetry={retry}
        >
          <Suspense
            fallback={<PageSkeleton layout={pageArchetype(tab.component_key)} />}
          >
            <Comp key={`${tab.path}:${remount}`} />
          </Suspense>
        </TabErrorBoundary>
      ) : null,
    [Comp, remount, retry, tab.component_key, tab.path],
  );

  if (tab.iframe) {
    const src = tab.linkUrl || tab.path;
    return (
      <Activity mode={active ? "visible" : "hidden"}>
        <div
          className={`fa-tab-pane${active ? " is-current" : ""}`}
          role="tabpanel"
          aria-label={label}
          aria-hidden={active ? undefined : true}
          inert={!active}
          data-tab-path={tab.path}
        >
          <TabActiveContext.Provider value={active}>
            <IframePane key={`${tab.path}:${remount}`} src={src} title={label} />
          </TabActiveContext.Provider>
        </div>
      </Activity>
    );
  }

  if (!Comp) {
    return (
      <Activity mode={active ? "visible" : "hidden"}>
        <div
          key={`${tab.path}:${remount}`}
          className={`fa-tab-pane${active ? " is-current" : ""}`}
          role="tabpanel"
          aria-label={label}
          aria-hidden={active ? undefined : true}
          inert={!active}
        >
          <div className="fa-state-page">
            <div className="fa-state-panel" role="alert">
              <h1>{t("states.unknownPageTitle")}</h1>
              <p>{t("states.unknownPageBody", { key: tab.component_key })}</p>
              <code style={{ color: "var(--fa-text-2)" }}>{tab.component_key}</code>
            </div>
          </div>
        </div>
      </Activity>
    );
  }

  return (
    <Activity mode={active ? "visible" : "hidden"}>
      <div
        className={`fa-tab-pane${active ? " is-current" : ""}`}
        role="tabpanel"
        aria-label={label}
        aria-hidden={active ? undefined : true}
        inert={!active}
        data-tab-path={tab.path}
      >
        <TabActiveContext.Provider value={active}>
          {body}
        </TabActiveContext.Provider>
      </div>
    </Activity>
  );
});

/** Keep opened tab pages mounted; React Activity suspends inactive ones. */
export function TabKeepAlive() {
  const { flat, error, loading, reload } = useMenus();
  const { tabs, remountKeys, refreshTab } = useTabs();
  const active = useTabActivePath();
  const { t } = useTranslation();
  const [visited, setVisited] = useState<TabVisits>(() => []);

  useEffect(() => {
    setVisited((previous) => addVisit(previous, active));
  }, [active]);

  useEffect(() => {
    setVisited((previous) => pruneVisits(previous, tabs.map((tab) => tab.path)));
  }, [tabs]);

  const mountable = useMemo(
    () => mostRecent(visited, active, MAX_OPEN_TABS),
    [active, visited],
  );

  // First boot without a cached menu tree: keep the page chrome and show a
  // page-shaped skeleton instead of a blocking full-area spinner.
  if (flat === null || (loading && flat.length === 0)) {
    return <PageSkeleton />;
  }

  if (error && flat.length === 0) {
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

  // Menus can arrive a commit before the tab list hydrates; avoid a one-frame
  // "no menu" flash while the shell is still assembling.
  if (!tabs.length && (loading || flat.length > 0)) {
    return <PageSkeleton />;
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
      {error ? (
        <div className="fa-card" style={{ marginBottom: "var(--fa-space-4)" }}>
          <AdminState
            tone="error"
            title={t("states.menuErrorTitle")}
            description={error}
            action={
              <Button size="small" onClick={() => void reload()}>
                {t("states.retry")}
              </Button>
            }
          />
        </div>
      ) : null}
      {tabs.map((tab) => {
        const remount = remountKeys[tab.path] ?? 0;
        const isActive = tab.path === active || tab.path.split("?")[0] === active;
        // keep_alive=false: unmount when inactive so state resets on revisit.
        if (!tab.keepAlive && !isActive) return null;
        // Restored tabs stay unmounted until first activation, so they do not
        // fire data requests on boot.
        if (!isPaneMounted(visited, tab.path, active)) return null;
        // Soft cap: only the most recent N visited panes stay mounted.
        if (!isActive && !mountable.has(tab.path)) return null;
        return (
          <KeepAlivePane
            key={tab.path}
            tab={tab}
            active={isActive}
            remount={remount}
            onRefresh={refreshTab}
          />
        );
      })}
    </div>
  );
}
