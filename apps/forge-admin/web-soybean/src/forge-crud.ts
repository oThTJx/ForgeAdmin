import {
  fileToBase64,
  tableColumns,
  type CrudResource,
  type FieldEditor,
  type SelectOption,
} from "@forge/admin-core";
import { computed, reactive } from "vue";
import { adminApi } from "./forge-client";
import { clearOptionCache, loadOptions } from "./forge-options";

export type CrudRow = Record<string, unknown>;

export type CrudControllerOptions = {
  tree?: boolean;
  parentField?: string;
};

function buildTree(rows: CrudRow[], idField: string, parentField: string): CrudRow[] {
  const byId = new Map<string, CrudRow>();
  for (const row of rows) byId.set(String(row[idField]), { ...row });
  const roots: CrudRow[] = [];
  for (const row of byId.values()) {
    const parentId = row[parentField] == null ? null : String(row[parentField]);
    const parent = parentId ? byId.get(parentId) : undefined;
    if (parent && parent !== row) {
      const children = (parent.children as CrudRow[] | undefined) ?? [];
      children.push(row);
      parent.children = children;
    } else {
      roots.push(row);
    }
  }
  const sortRows = (list: CrudRow[]) => {
    list.sort((a, b) => Number(a.sort ?? 0) - Number(b.sort ?? 0));
    for (const row of list) if (row.children) sortRows(row.children as CrudRow[]);
  };
  sortRows(roots);
  return roots;
}

function flattenTree(
  nodes: CrudRow[],
  idField: string,
  expanded: Set<string>,
  depth = 0,
  out: Array<CrudRow & { __depth: number; __hasChildren: boolean }> = [],
) {
  for (const node of nodes) {
    const children = (node.children as CrudRow[] | undefined) ?? [];
    out.push({ ...node, __depth: depth, __hasChildren: children.length > 0 });
    if (children.length && expanded.has(String(node[idField]))) {
      flattenTree(children, idField, expanded, depth + 1, out);
    }
  }
  return out;
}

export function createCrudController(resource: CrudResource, options: CrudControllerOptions = {}) {
  const tree = options.tree ?? false;
  const parentField = options.parentField ?? "parent_id";
  const state = reactive({
    rows: [] as Array<CrudRow & { __depth?: number; __hasChildren?: boolean }>,
    total: 0,
    loading: true,
    page: 1,
    pageSize: resource.pageSize,
    query: "",
    appliedQuery: "",
    sort: null as { field: string; desc: boolean } | null,
    selected: [] as string[],
    expanded: new Set<string>(),
    relations: {} as Record<string, Map<string, string>>,
  });

  const columns = computed(() => tableColumns(resource));

  async function loadRelations() {
    const entries = columns.value.filter(
      (column) => column.editor?.type === "asyncSelect" && !column.hideInTable,
    );
    const pairs = await Promise.all(
      entries.map(async (column) => {
        const options = await loadOptions(column.editor).catch(() => []);
        return [
          column.key,
          new Map(options.map((option) => [String(option.value), option.label ?? String(option.value)])),
        ] as const;
      }),
    );
    state.relations = Object.fromEntries(pairs);
  }

  async function load() {
    state.loading = true;
    try {
      if (tree) {
        const body = await adminApi.listResource(resource, { limit: 200 });
        let list = body.data ?? [];
        if (state.appliedQuery) {
          const needle = state.appliedQuery.toLowerCase();
          list = list.filter((row) =>
            columns.value.some((column) => String(row[column.key] ?? "").toLowerCase().includes(needle)),
          );
          state.rows = list as typeof state.rows;
          state.total = list.length;
          return;
        }
        const built = buildTree(list, resource.idField, parentField);
        if (!state.expanded.size) {
          for (const node of built) state.expanded.add(String(node[resource.idField]));
        }
        state.rows = flattenTree(built, resource.idField, state.expanded) as typeof state.rows;
        state.total = body.total ?? list.length;
        return;
      }
      const body = await adminApi.listResource(resource, {
        start: (state.page - 1) * state.pageSize,
        limit: state.pageSize,
        q: state.appliedQuery || undefined,
        sort: state.sort?.field,
        order: state.sort?.desc ? "desc" : "asc",
      });
      state.rows = body.data ?? [];
      state.total = body.total ?? 0;
    } finally {
      state.loading = false;
    }
  }

  function applyQuery(query: string) {
    state.query = query;
    state.appliedQuery = query;
    state.page = 1;
    return load();
  }

  function setPage(page: number) {
    state.page = page;
    return load();
  }

  function setPageSize(size: number) {
    state.pageSize = size;
    state.page = 1;
    return load();
  }

  function toggleSort(field: string) {
    state.sort = state.sort?.field === field ? (state.sort.desc ? null : { field, desc: true }) : { field, desc: false };
    return load();
  }

  function setSort(field: string | null, desc = false) {
    state.sort = field ? { field, desc } : null;
    state.page = 1;
    return load();
  }

  function toggleExpanded(id: string) {
    if (state.expanded.has(id)) state.expanded.delete(id);
    else state.expanded.add(id);
    return load();
  }

  async function save(
    values: CrudRow,
    mode: "create" | "edit",
    row?: CrudRow,
  ): Promise<void> {
    const payload = { ...values };
    if (resource.capabilities.versionField && row) {
      payload[resource.capabilities.versionField] = row[resource.capabilities.versionField];
    }
    const body = resource.toBody ? resource.toBody(payload, { mode, row }) : payload;
    const key = crypto.randomUUID?.() ?? `${Date.now()}-${Math.random().toString(36).slice(2)}`;
    if (mode === "edit" && row) {
      await adminApi.updateRecord(resource, String(row[resource.idField]), body, key);
    } else {
      await adminApi.createRecord(resource, body, key);
    }
    clearOptionCache();
    await load();
  }

  async function deleteRow(row: CrudRow) {
    await adminApi.deleteRecord(resource, String(row[resource.idField]));
    await load();
  }

  async function batchDelete(ids: string[]) {
    const result = await adminApi.batchDelete(resource, ids);
    state.selected = [];
    await load();
    return result;
  }

  async function resetPassword(row: CrudRow, password: string) {
    await adminApi.resetPassword(resource, String(row[resource.idField]), password);
  }

  async function recycle() {
    const body = await adminApi.recycle(resource);
    return body.data ?? [];
  }

  async function restore(id: string) {
    await adminApi.restore(resource, id);
    await load();
  }

  async function purge(id: string) {
    await adminApi.purge(resource, id);
  }

  async function exportXlsx() {
    return adminApi.exportXlsx(resource, {}, state.appliedQuery || undefined);
  }

  async function importXlsx(file: File) {
    const content = await fileToBase64(file);
    const result = await adminApi.importXlsx(resource, content);
    await load();
    return result;
  }

  function relationLabel(columnKey: string, value: unknown): string | undefined {
    if (value == null) return undefined;
    return state.relations[columnKey]?.get(String(value));
  }

  function fieldOptions(editor: FieldEditor): Promise<SelectOption[]> {
    return loadOptions(editor);
  }

  function toggleSelected(id: string) {
    state.selected = state.selected.includes(id)
      ? state.selected.filter((item) => item !== id)
      : [...state.selected, id];
  }

  return {
    resource,
    tree,
    parentField,
    state,
    columns,
    load,
    loadRelations,
    applyQuery,
    setPage,
    setPageSize,
    toggleSort,
    setSort,
    toggleExpanded,
    save,
    deleteRow,
    batchDelete,
    resetPassword,
    recycle,
    restore,
    purge,
    exportXlsx,
    importXlsx,
    relationLabel,
    fieldOptions,
    toggleSelected,
  };
}

export type CrudController = ReturnType<typeof createCrudController>;
