import type { QueryClient, QueryKey } from "@tanstack/react-query";

export type ResourceSort = {
  field: string;
  direction: "asc" | "desc";
};

export type ResourceListInput = {
  page: number;
  pageSize: number;
  q?: string;
  filters?: Record<string, string | number | boolean>;
  sort?: ResourceSort;
  tree: boolean;
};

const RESOURCE_LIST = "resource-list";

export function resourceListPrefix(resourceId: string): QueryKey {
  return ["admin", RESOURCE_LIST, resourceId];
}

export function resourceListKey(
  resourceId: string,
  input: ResourceListInput,
): QueryKey {
  const filters = Object.fromEntries(
    Object.entries(input.filters ?? {})
      .filter(([, value]) => value !== "")
      .sort(([left], [right]) => left.localeCompare(right)),
  );
  return [
    ...resourceListPrefix(resourceId),
    {
      page: input.page,
      pageSize: input.pageSize,
      ...(input.q ? { q: input.q } : {}),
      ...(Object.keys(filters).length ? { filters } : {}),
      ...(input.sort ? { sort: input.sort } : {}),
      tree: input.tree,
    },
  ];
}

export function relationOptionsKey(
  endpoint: string,
  labelField?: string,
  valueField?: string,
  variant?: string,
): QueryKey {
  return [
    "admin",
    "relation-options",
    endpoint,
    labelField ?? "",
    valueField ?? "id",
    variant ?? "",
  ];
}

export function invalidateResourceLists(
  client: QueryClient,
  resourceId: string,
): Promise<void> {
  return client.invalidateQueries({
    queryKey: resourceListPrefix(resourceId),
  });
}

/**
 * Drop stale pagination entries for a resource, keeping only `keepKey`.
 * Without this, each page flip leaves another cache row forever (or until gcTime).
 */
export function pruneListPages(
  client: QueryClient,
  resourceId: string,
  keepKey: QueryKey,
): void {
  const keep = JSON.stringify(keepKey);
  client.removeQueries({
    queryKey: resourceListPrefix(resourceId),
    predicate: (query) => JSON.stringify(query.queryKey) !== keep,
  });
}
