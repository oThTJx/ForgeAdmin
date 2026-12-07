import {
  addSavedView,
  applySavedView,
  createSavedViewProvider,
  loadListViews,
  saveListViews,
  toggleColumn,
  type ListViewColumn,
  type ListViewFilters,
  type ListViewsState,
  type SavedListView,
  type SavedView,
} from "@/admin";
import { App } from "antd";
import { useCallback, useEffect, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { client } from "./forge-client";

export type { ListViewColumn, ListViewFilters, SavedListView };

export type UseListViewsOptions = {
  /**
   * Server saved-views require a registered AdminResourceSpec.
   * Custom pages (e.g. member.users) should pass `false` and keep views local-only.
   */
  remote?: boolean;
};

function toLocalView(view: SavedView, defaults: string[]): SavedListView {
  const visible = view.columns.filter((key) => defaults.includes(key));
  const filters =
    view.filters && typeof view.filters === "object" && !Array.isArray(view.filters)
      ? (view.filters as ListViewFilters)
      : {};
  return {
    id: view.id,
    name: view.name,
    visible: visible.length ? visible : defaults,
    filters,
  };
}

/**
 * Column visibility (local) + named saved views (server-first with local fallback).
 */
export function useListViews(
  resourceId: string,
  columns: ListViewColumn[],
  options: UseListViewsOptions = {},
) {
  const remote = options.remote !== false;
  const { t } = useTranslation();
  const { message } = App.useApp();
  const defaults = useMemo(() => columns.map((column) => column.key), [columns]);
  const signature = defaults.join("|");
  const localKey = `resource:${resourceId}`;
  const [state, setState] = useState<ListViewsState>(() => loadListViews(localKey, defaults));
  const [syncing, setSyncing] = useState(false);
  const provider = useMemo(() => createSavedViewProvider(client), []);

  useEffect(() => {
    setState(loadListViews(localKey, defaults));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [localKey, signature]);

  useEffect(() => {
    if (!remote) {
      setSyncing(false);
      return;
    }
    let cancelled = false;
    setSyncing(true);
    void provider
      .list(resourceId)
      .then((rows) => {
        if (cancelled) return;
        setState((prev) => {
          const next: ListViewsState = {
            ...prev,
            views: rows.map((view) => toLocalView(view, defaults)),
          };
          saveListViews(localKey, next);
          return next;
        });
      })
      .catch(() => {
        if (!cancelled) message.warning(t("listViews.syncFailed"));
      })
      .finally(() => {
        if (!cancelled) setSyncing(false);
      });
    return () => {
      cancelled = true;
    };
  }, [defaults, localKey, message, provider, remote, resourceId, t]);

  const persistLocal = useCallback(
    (next: ListViewsState) => {
      setState(next);
      saveListViews(localKey, next);
    },
    [localKey],
  );

  const setVisible = useCallback(
    (next: string[]) => {
      if (!next.length) return;
      persistLocal({ ...state, visible: next });
    },
    [persistLocal, state],
  );

  const setFilters = useCallback(
    (next: ListViewFilters) => {
      const current = state.filters;
      const keys = new Set([...Object.keys(current), ...Object.keys(next)]);
      if ([...keys].every((key) => current[key] === next[key])) return;
      persistLocal({ ...state, filters: next });
    },
    [persistLocal, state],
  );

  const saveView = useCallback(
    async (name: string) => {
      const trimmed = name.trim();
      if (!trimmed) return;
      if (!remote) {
        persistLocal(addSavedView(state, trimmed));
        message.success(t("listViews.saved"));
        return;
      }
      try {
        const created = await provider.create({
          resource_id: resourceId,
          name: trimmed,
          visibility: "private",
          columns: state.visible,
          filters: state.filters,
        });
        const local = toLocalView(created, defaults);
        persistLocal({
          ...state,
          views: [...state.views.filter((view) => view.name !== trimmed && view.id !== local.id), local],
        });
        message.success(t("listViews.saved"));
      } catch (error) {
        message.error((error as Error).message || t("listViews.saveFailed"));
      }
    },
    [defaults, message, persistLocal, provider, remote, resourceId, state, t],
  );

  const applyView = useCallback(
    (view: SavedListView) => persistLocal(applySavedView(state, view, defaults)),
    [defaults, persistLocal, state],
  );

  const deleteView = useCallback(
    async (id: string) => {
      if (remote) {
        try {
          await provider.remove(id);
        } catch {
          /* still drop local copy */
        }
      }
      persistLocal({
        ...state,
        views: state.views.filter((view) => view.id !== id),
      });
    },
    [persistLocal, provider, remote, state],
  );

  const reset = useCallback(
    () => persistLocal({ ...state, visible: defaults, filters: {} }),
    [defaults, persistLocal, state],
  );

  const toggle = useCallback(
    (columnKey: string) => {
      const next = toggleColumn(state.visible, columnKey, defaults);
      if (next.length) persistLocal({ ...state, visible: next });
    },
    [defaults, persistLocal, state],
  );

  return {
    columns,
    visible: state.visible,
    filters: state.filters,
    views: state.views,
    syncing,
    setVisible,
    setFilters,
    toggle,
    saveView,
    applyView,
    deleteView,
    reset,
  };
}
