import { addSavedView, applySavedView, loadListViews, saveListViews, toggleColumn, type ListViewColumn, type ListViewFilters, type ListViewsState, type SavedListView } from "@/core/query/saved-view-state";
import { createSavedViewProvider, type SavedView } from "@/core/resources/saved-views";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { App } from "antd";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { client } from "@/runtime/forge-client";

export type { ListViewColumn, ListViewFilters, SavedListView };

export type UseListViewsOptions = {
  /**
   * Server saved-views require a registered AdminResourceSpec.
   * Custom pages (e.g. member.users) should pass `false` and keep views local-only.
   */
  remote?: boolean;
};

function savedViewsKey(resourceId: string) {
  return ["admin", "saved-views", resourceId] as const;
}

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

type LocalPrefs = {
  visible: string[];
  filters: ListViewFilters;
  /** Used only when `remote` is false (or while remote has never resolved). */
  localViews: SavedListView[];
};

/**
 * Column visibility + named saved views.
 *
 * Ownership:
 * - `visible` / `filters` are local prefs (localStorage).
 * - When `remote`, named `views` are derived from the TanStack Query cache —
 *   never copied back into React state via an effect (that echo caused update loops).
 * - When local-only, `views` live in local prefs.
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
  const [prefs, setPrefs] = useState<LocalPrefs>(() => {
    const loaded = loadListViews(localKey, defaults);
    return {
      visible: loaded.visible,
      filters: loaded.filters,
      localViews: loaded.views,
    };
  });
  const provider = useMemo(() => createSavedViewProvider(client), []);
  const queryClient = useQueryClient();
  const queryKey = useMemo(() => savedViewsKey(resourceId), [resourceId]);
  const savedViews = useQuery({
    queryKey,
    queryFn: () => provider.list(resourceId),
    enabled: remote,
    retry: false,
    refetchOnMount: false,
  });
  const lastError = useRef<unknown>(null);

  useEffect(() => {
    const loaded = loadListViews(localKey, defaults);
    setPrefs({
      visible: loaded.visible,
      filters: loaded.filters,
      localViews: loaded.views,
    });
    // `signature` is the content identity of `defaults`; array identity churn
    // must not reset the user's visibility on every render.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [localKey, signature]);

  useEffect(() => {
    if (!savedViews.error || savedViews.error === lastError.current) return;
    lastError.current = savedViews.error;
    message.warning(t("listViews.syncFailed"));
  }, [message, savedViews.error, t]);

  const views = useMemo(() => {
    if (remote && savedViews.data) {
      return savedViews.data.map((view) => toLocalView(view, defaults));
    }
    return prefs.localViews;
  }, [defaults, prefs.localViews, remote, savedViews.data]);

  const persistPrefs = useCallback(
    (next: LocalPrefs) => {
      setPrefs(next);
      const snapshot: ListViewsState = {
        visible: next.visible,
        filters: next.filters,
        views: next.localViews,
      };
      saveListViews(localKey, snapshot);
    },
    [localKey],
  );

  const setVisible = useCallback(
    (next: string[]) => {
      if (!next.length) return;
      setPrefs((prev) => {
        if (
          next.length === prev.visible.length &&
          next.every((key, index) => key === prev.visible[index])
        ) {
          return prev;
        }
        const updated = { ...prev, visible: next };
        saveListViews(localKey, {
          visible: updated.visible,
          filters: updated.filters,
          views: updated.localViews,
        });
        return updated;
      });
    },
    [localKey],
  );

  const setFilters = useCallback(
    (next: ListViewFilters) => {
      setPrefs((prev) => {
        const current = prev.filters;
        const keys = new Set([...Object.keys(current), ...Object.keys(next)]);
        if ([...keys].every((key) => current[key] === next[key])) return prev;
        const updated = { ...prev, filters: next };
        saveListViews(localKey, {
          visible: updated.visible,
          filters: updated.filters,
          views: updated.localViews,
        });
        return updated;
      });
    },
    [localKey],
  );

  const saveView = useCallback(
    async (name: string) => {
      const trimmed = name.trim();
      if (!trimmed) return;
      if (!remote) {
        const nextState: ListViewsState = {
          visible: prefs.visible,
          filters: prefs.filters,
          views: prefs.localViews,
        };
        const withView = addSavedView(nextState, trimmed);
        persistPrefs({
          visible: withView.visible,
          filters: withView.filters,
          localViews: withView.views,
        });
        message.success(t("listViews.saved"));
        return;
      }
      try {
        const created = await provider.create({
          resource_id: resourceId,
          name: trimmed,
          visibility: "private",
          columns: prefs.visible,
          filters: prefs.filters,
        });
        queryClient.setQueryData<SavedView[]>(queryKey, (previous = []) => [
          created,
          ...previous.filter(
            (view) => view.name !== trimmed && view.id !== created.id,
          ),
        ]);
        message.success(t("listViews.saved"));
      } catch (error) {
        message.error((error as Error).message || t("listViews.saveFailed"));
      }
    },
    [
      message,
      persistPrefs,
      prefs.filters,
      prefs.localViews,
      prefs.visible,
      provider,
      queryClient,
      queryKey,
      remote,
      resourceId,
      t,
    ],
  );

  const applyView = useCallback(
    (view: SavedListView) => {
      const applied = applySavedView(
        {
          visible: prefs.visible,
          filters: prefs.filters,
          views: prefs.localViews,
        },
        view,
        defaults,
      );
      persistPrefs({
        visible: applied.visible,
        filters: applied.filters,
        localViews: prefs.localViews,
      });
    },
    [defaults, persistPrefs, prefs.filters, prefs.localViews, prefs.visible],
  );

  const deleteView = useCallback(
    async (id: string) => {
      if (remote) {
        try {
          await provider.remove(id);
        } catch {
          /* still drop cache copy */
        }
        queryClient.setQueryData<SavedView[]>(queryKey, (previous = []) =>
          previous.filter((view) => view.id !== id),
        );
        return;
      }
      persistPrefs({
        ...prefs,
        localViews: prefs.localViews.filter((view) => view.id !== id),
      });
    },
    [persistPrefs, prefs, provider, queryClient, queryKey, remote],
  );

  const reset = useCallback(
    () =>
      persistPrefs({
        ...prefs,
        visible: defaults,
        filters: {},
      }),
    [defaults, persistPrefs, prefs],
  );

  const toggle = useCallback(
    (columnKey: string) => {
      const next = toggleColumn(prefs.visible, columnKey, defaults);
      if (next.length) persistPrefs({ ...prefs, visible: next });
    },
    [defaults, persistPrefs, prefs],
  );

  return useMemo(
    () => ({
      columns,
      visible: prefs.visible,
      filters: prefs.filters,
      views,
      syncing: remote && savedViews.isFetching,
      setVisible,
      setFilters,
      toggle,
      saveView,
      applyView,
      deleteView,
      reset,
    }),
    [
      applyView,
      columns,
      deleteView,
      prefs.filters,
      prefs.visible,
      remote,
      reset,
      saveView,
      savedViews.isFetching,
      setFilters,
      setVisible,
      toggle,
      views,
    ],
  );
}
