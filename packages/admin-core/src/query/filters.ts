/** Supported Refine / Forge list filter operators. */
export const SUPPORTED_OPERATORS = [
  "eq",
  "ne",
  "lt",
  "gt",
  "lte",
  "gte",
  "in",
  "nin",
  "contains",
  "ncontains",
  "null",
  "nnull",
] as const;

export type FilterOperator = (typeof SUPPORTED_OPERATORS)[number];

export type CrudFilter = {
  field: string;
  operator: FilterOperator | string;
  value?: unknown;
};

export type CrudSorter = {
  field: string;
  order: "asc" | "desc";
};

export type ListQueryRequest = {
  start?: number;
  limit?: number;
  page?: number;
  pageSize?: number;
  q?: string;
  sort?: string;
  order?: "asc" | "desc";
  sorters?: CrudSorter[];
  filters?: CrudFilter[] | Record<string, string | number | boolean | undefined | null>;
  /** Relation expand names (`expand=customer,line_items`). */
  expand?: string[];
  meta?: Record<string, string | number | boolean | undefined | null>;
};

function assertOperator(op: string): asserts op is FilterOperator {
  if (!(SUPPORTED_OPERATORS as readonly string[]).includes(op)) {
    throw new Error(`unsupported filter operator: ${op}`);
  }
}

function appendFilter(
  qs: URLSearchParams,
  index: number,
  field: string,
  operator: string,
  value: unknown,
) {
  assertOperator(operator);
  qs.set(`filters[${index}][field]`, field);
  qs.set(`filters[${index}][operator]`, operator);
  if (value === undefined || value === null) return;
  if (Array.isArray(value)) {
    value.forEach((item, i) => {
      qs.set(`filters[${index}][value][${i}]`, String(item));
    });
    return;
  }
  qs.set(`filters[${index}][value]`, String(value));
}

/**
 * Normalize Refine filters, sorters, pagination, expand, and meta into the
 * backend query contract. Returns `URLSearchParams` (not a leading `?`).
 */
export function buildListQuery(request: ListQueryRequest): URLSearchParams {
  const qs = new URLSearchParams();

  const hasPage =
    request.page != null || request.pageSize != null;
  const hasRange =
    request.start != null || request.limit != null;
  if (hasPage && hasRange) {
    throw new Error("conflicting pagination modes");
  }

  if (hasPage) {
    if (request.page != null) qs.set("pagination[page]", String(request.page));
    if (request.pageSize != null) {
      qs.set("pagination[pageSize]", String(request.pageSize));
    }
  } else {
    if (request.start != null) qs.set("_start", String(request.start));
    if (request.limit != null) {
      qs.set("_end", String((request.start ?? 0) + request.limit));
    }
  }

  if (request.q) qs.set("q", request.q);

  const sorters =
    request.sorters ??
    (request.sort
      ? [{ field: request.sort, order: request.order ?? "asc" }]
      : []);
  sorters.forEach((sorter, index) => {
    qs.set(`sorters[${index}][field]`, sorter.field);
    qs.set(`sorters[${index}][order]`, sorter.order);
  });
  // Legacy simple-rest sort keys for older shells.
  if (request.sort) {
    qs.set("_sort", request.sort);
    qs.set("_order", request.order ?? "asc");
  }

  let filterIndex = 0;
  if (Array.isArray(request.filters)) {
    for (const filter of request.filters) {
      appendFilter(
        qs,
        filterIndex++,
        filter.field,
        filter.operator,
        filter.value,
      );
    }
  } else {
    for (const [key, value] of Object.entries(request.filters ?? {})) {
      if (value === undefined || value === null || value === "") continue;
      const contains = key.endsWith("_contains");
      const field = contains ? key.slice(0, -"_contains".length) : key;
      const operator = contains ? "contains" : "eq";
      // Flat keys remain for simple-rest; also emit nested Refine form.
      qs.set(key, String(value));
      appendFilter(qs, filterIndex++, field, operator, value);
    }
  }

  for (const name of request.expand ?? []) {
    if (!name) continue;
    qs.append("expand", name);
  }

  for (const [key, value] of Object.entries(request.meta ?? {})) {
    if (value === undefined || value === null || value === "") continue;
    qs.set(`meta[${key}]`, String(value));
  }

  return qs;
}

export function buildListQueryString(request: ListQueryRequest): string {
  const text = buildListQuery(request).toString();
  return text ? `?${text}` : "";
}
