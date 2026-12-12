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
    setState(loadListViews(localKey, defaults));
    // `signature` is the content identity of `defaults`; array identity churn
    // must not reset the user's visibility on every render.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [localKey, signature]);

  useEffect(() => {
    if (!remote || !savedViews.data) return;
    setState((prev) => {
      const next: ListViewsState = {
        ...prev,
        views: savedViews.data.map((view) => toLocalView(view, defaults)),
      };
      saveListViews(localKey, next);
      return next;
    });
  }, [defaults, localKey, remote, savedViews.data]);

  useEffect(() => {
    if (!savedViews.error || savedViews.error === lastError.current) return;
    lastError.current = savedViews.error;
    message.warning(t("listViews.syncFailed"));
  }, [message, savedViews.error, t]);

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
      defaults,
      message,
      persistLocal,
      provider,
      queryClient,
      queryKey,
      remote,
      resourceId,
      state,
      t,
    ],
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
      if (remote) {
        queryClient.setQueryData<SavedView[]>(queryKey, (previous = []) =>
          previous.filter((view) => view.id !== id),
        );
      }
    },
    [persistLocal, provider, queryClient, queryKey, remote, state],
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
    syncing: remote && savedViews.isFetching,
    setVisible,
    setFilters,
    toggle,
    saveView,
    applyView,
    deleteView,
    reset,
  };
}
