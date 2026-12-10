export type ListViewColumn = { key: string; label: string };
export type ListViewFilters = Record<string, string | number | boolean>;
export type SavedListView = {
  id: string;
  name: string;
  visible: string[];
  filters: ListViewFilters;
};
export type ListViewsState = {
  visible: string[];
  filters: ListViewFilters;
  views: SavedListView[];
};

const PREFIX = "forge.list_views.";

export function listViewsStorageKey(key: string): string {
  return `${PREFIX}${key}`;
}

export function loadListViews(
  key: string,
  defaults: string[],
  storage: Pick<Storage, "getItem"> = localStorage,
): ListViewsState {
  try {
    const raw = storage.getItem(listViewsStorageKey(key));
    if (!raw) return { visible: defaults, filters: {}, views: [] };
    const parsed = JSON.parse(raw) as Partial<ListViewsState>;
    const known = new Set(defaults);
    const visible = (parsed.visible ?? []).filter((item) => known.has(item));
    const filters = sanitizeFilters(parsed.filters, known);
    const views = (parsed.views ?? [])
      .filter((view) => view && typeof view.name === "string" && Array.isArray(view.visible))
      .map((view) => ({
        id: String(view.id ?? view.name),
        name: String(view.name),
        visible: view.visible.filter((item) => known.has(item)),
        filters: sanitizeFilters(view.filters, known),
      }));
    return { visible: visible.length ? visible : defaults, filters, views };
  } catch {
    return { visible: defaults, filters: {}, views: [] };
  }
}

function sanitizeFilters(value: unknown, known: Set<string>): ListViewFilters {
  if (!value || typeof value !== "object" || Array.isArray(value)) return {};
  const out: ListViewFilters = {};
  for (const [key, item] of Object.entries(value)) {
    if (!known.has(key)) continue;
    if (typeof item === "string" || typeof item === "number" || typeof item === "boolean") {
      out[key] = item;
    }
  }
  return out;
}

export function saveListViews(
  key: string,
  state: ListViewsState,
  storage: Pick<Storage, "setItem"> = localStorage,
) {
  try {
    storage.setItem(listViewsStorageKey(key), JSON.stringify(state));
  } catch {
    /* quota/private mode */
  }
}

export function addSavedView(state: ListViewsState, name: string): ListViewsState {
  const trimmed = name.trim();
  if (!trimmed) return state;
  return {
    visible: state.visible,
    filters: state.filters,
    views: [
      ...state.views.filter((view) => view.name !== trimmed),
      {
        id: `${Date.now()}`,
        name: trimmed,
        visible: state.visible,
        filters: state.filters,
      },
    ],
  };
}

export function applySavedView(state: ListViewsState, view: SavedListView, defaults: string[]): ListViewsState {
  return {
    filters: view.filters,
    views: state.views,
    visible: view.visible.length ? view.visible : defaults,
  };
}

export function deleteSavedView(state: ListViewsState, id: string): ListViewsState {
  return {
    visible: state.visible,
    filters: state.filters,
    views: state.views.filter((view) => view.id !== id),
  };
}

export function toggleColumn(visible: string[], key: string, defaults: string[]): string[] {
  if (visible.includes(key)) {
    const next = visible.filter((item) => item !== key);
    return next.length ? next : visible;
  }
  // Keep default ordering.
  return defaults.filter((item) => item === key || visible.includes(item));
}

export function createColumnState(
  visible: string[],
  columns: ListViewColumn[],
): Record<string, { show: boolean }> {
  const set = new Set(visible);
  const state: Record<string, { show: boolean }> = {};
  for (const column of columns) state[column.key] = { show: set.has(column.key) };
  return state;
}
