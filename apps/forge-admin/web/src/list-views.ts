import {
  addSavedView,
  applySavedView,
  deleteSavedView,
  loadListViews,
  saveListViews,
  toggleColumn,
  type ListViewColumn,
  type ListViewsState,
  type SavedListView,
} from "@forge/admin-core";
import { useCallback, useEffect, useMemo, useState } from "react";

export type { ListViewColumn, SavedListView };

/**
 * Per-browser column visibility + named saved views for a list page.
 * Persistence and validation live in `@forge/admin-core`.
 */
export function useListViews(key: string, columns: ListViewColumn[]) {
  const defaults = useMemo(() => columns.map((column) => column.key), [columns]);
  const signature = defaults.join("|");
  const [state, setState] = useState<ListViewsState>(() => loadListViews(key, defaults));

  useEffect(() => {
    setState(loadListViews(key, defaults));
    // signature covers column set changes; key covers user/resource switches.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key, signature]);

  const persist = useCallback(
    (next: ListViewsState) => {
      setState(next);
      saveListViews(key, next);
    },
    [key],
  );

  const setVisible = useCallback(
    (next: string[]) => {
      if (!next.length) return;
      persist({ ...state, visible: next });
    },
    [persist, state],
  );

  const saveView = useCallback(
    (name: string) => persist(addSavedView(state, name)),
    [persist, state],
  );

  const applyView = useCallback(
    (view: SavedListView) => persist(applySavedView(state, view, defaults)),
    [defaults, persist, state],
  );

  const deleteView = useCallback(
    (id: string) => persist(deleteSavedView(state, id)),
    [persist, state],
  );

  const reset = useCallback(() => persist({ ...state, visible: defaults }), [defaults, persist, state]);

  const toggle = useCallback(
    (columnKey: string) => {
      const next = toggleColumn(state.visible, columnKey, defaults);
      if (next.length) persist({ ...state, visible: next });
    },
    [defaults, persist, state],
  );

  return {
    columns,
    visible: state.visible,
    views: state.views,
    setVisible,
    toggle,
    saveView,
    applyView,
    deleteView,
    reset,
  };
}
