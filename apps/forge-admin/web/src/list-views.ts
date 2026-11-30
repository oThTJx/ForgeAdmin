import { useCallback, useEffect, useMemo, useState } from "react";

export type ListViewColumn = { key: string; label: string };

type SavedView = { id: string; name: string; visible: string[] };
type Stored = { visible: string[]; views: SavedView[] };

function storageKey(key: string): string {
  return `forge.list_views.${key}`;
}

function load(key: string, defaults: string[]): Stored {
  try {
    const raw = localStorage.getItem(storageKey(key));
    if (!raw) return { visible: defaults, views: [] };
    const parsed = JSON.parse(raw) as Partial<Stored>;
    const known = new Set(defaults);
    const visible = (parsed.visible ?? []).filter((k) => known.has(k));
    const views = (parsed.views ?? [])
      .filter((v) => v && typeof v.name === "string" && Array.isArray(v.visible))
      .map((v) => ({
        id: String(v.id ?? v.name),
        name: String(v.name),
        visible: v.visible.filter((k) => known.has(k)),
      }));
    return { visible: visible.length ? visible : defaults, views };
  } catch {
    return { visible: defaults, views: [] };
  }
}

/**
 * Per-browser column visibility + named saved views for a list page.
 * `storageKey` should be stable per resource (and user when available).
 */
export function useListViews(key: string, columns: ListViewColumn[]) {
  const keys = useMemo(() => columns.map((c) => c.key), [columns]);
  const signature = keys.join("|");
  const [visible, setVisibleState] = useState<string[]>(keys);
  const [views, setViews] = useState<SavedView[]>([]);

  useEffect(() => {
    const stored = load(key, keys);
    setVisibleState(stored.visible);
    setViews(stored.views);
    // signature covers column set changes; key covers user/resource switches.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key, signature]);

  const persist = useCallback(
    (nextVisible: string[], nextViews: SavedView[]) => {
      localStorage.setItem(
        storageKey(key),
        JSON.stringify({ visible: nextVisible, views: nextViews } satisfies Stored),
      );
    },
    [key],
  );

  const setVisible = useCallback(
    (next: string[]) => {
      if (!next.length) return;
      setVisibleState(next);
      persist(next, views);
    },
    [persist, views],
  );

  const saveView = useCallback(
    (name: string) => {
      const trimmed = name.trim();
      if (!trimmed) return;
      const next = [
        ...views.filter((v) => v.name !== trimmed),
        { id: `${Date.now()}`, name: trimmed, visible },
      ];
      setViews(next);
      persist(visible, next);
    },
    [persist, views, visible],
  );

  const applyView = useCallback(
    (view: SavedView) => {
      const next = view.visible.length ? view.visible : keys;
      setVisibleState(next);
      persist(next, views);
    },
    [keys, persist, views],
  );

  const deleteView = useCallback(
    (id: string) => {
      const next = views.filter((v) => v.id !== id);
      setViews(next);
      persist(visible, next);
    },
    [persist, views, visible],
  );

  const reset = useCallback(() => {
    setVisibleState(keys);
    persist(keys, views);
  }, [keys, persist, views]);

  return { columns, visible, setVisible, views, saveView, applyView, deleteView, reset };
}

