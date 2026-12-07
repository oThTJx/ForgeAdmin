import { Button } from "antd";
import {
  Suspense,
  memo,
  useCallback,
  useEffect,
  useState,
} from "react";
import { useTranslation } from "react-i18next";
import { useMenus } from "../menu-context";
import { componentRegistry } from "../registry";
import { TabActiveContext, useTabs, type AppTab } from "../tab-context";
import { AdminState } from "../components/AdminState";
import { PageSkeleton } from "../components/skeletons";
import { resolveI18n } from "../i18n";
import { pageArchetype } from "../shell/page-archetypes";
import { retryComponent } from "../shell/lazy-page";
import { addVisit, isPaneMounted, pruneVisits } from "../shell/tab-visits";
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
  const Comp = componentRegistry[tab.component_key];
  const label = resolveI18n(tab.title_i18n, tab.title);
  const retry = useCallback(() => {
    if (!Comp) return;
    retryComponent(Comp);
    onRefresh(tab.path);
  }, [Comp, onRefresh, tab.path]);
  const bindPane = useCallback(
    (node: HTMLDivElement | null) => {
      if (!node) return;
      if (active) {
        node.removeAttribute("hidden");
        node.removeAttribute("inert");
        node.removeAttribute("aria-hidden");
      } else {
        node.setAttribute("hidden", "");
        node.setAttribute("inert", "");
        node.setAttribute("aria-hidden", "true");
      }
    },
    [active],
  );

  if (!Comp) {
    return (
      <div
        key={`${tab.path}:${remount}`}
        ref={bindPane}
        className="fa-tab-pane"
        role="tabpanel"
        aria-label={label}
      >
        <div className="fa-state-page">
          <div className="fa-state-panel" role="alert">
            <h1>{t("states.unknownPageTitle")}</h1>
            <p>{t("states.unknownPageBody", { key: tab.component_key })}</p>
            <code style={{ color: "var(--fa-text-2)" }}>{tab.component_key}</code>
          </div>
        </div>
      </div>
    );
  }

  return (
    <div
      ref={bindPane}
      className="fa-tab-pane"
      role="tabpanel"
      aria-label={label}
      data-tab-path={tab.path}
    >
      <TabActiveContext.Provider value={active}>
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
      </TabActiveContext.Provider>
    </div>
  );
});

/** Keep opened tab pages mounted; hide inactive ones (admin multi-tab cache). */
export function TabKeepAlive() {
  const { flat, error, loading, reload } = useMenus();
  const { tabs, active, remountKeys, refreshTab } = useTabs();
  const { t } = useTranslation();
  const [visited, setVisited] = useState<Set<string>>(() => new Set());

  useEffect(() => {
    document
      .getElementById("forge-main-content")
      ?.scrollTo({ top: 0, left: 0, behavior: "auto" });
  }, [active]);

  useEffect(() => {
    setVisited((previous) => addVisit(previous, active));
  }, [active]);

  useEffect(() => {
    setVisited((previous) => pruneVisits(previous, tabs.map((tab) => tab.path)));
  }, [tabs]);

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
        const isActive = tab.path === active;
        // Tabs restored from the previous session stay unmounted until first
        // activation, so they do not fire data requests on boot.
        if (!isPaneMounted(visited, tab.path, active)) return null;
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
