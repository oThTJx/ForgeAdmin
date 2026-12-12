/** Supported list filter operators. */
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
  page?: number;
  pageSize?: number;
  q?: string;
  sorters?: CrudSorter[];
  filters?: CrudFilter[] | Record<string, string | number | boolean | undefined | null>;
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
  // The backend parses list values as JSON arrays or comma-separated strings.
  qs.set(
    `filters[${index}][value]`,
    Array.isArray(value) ? JSON.stringify(value) : String(value),
  );
}

/**
 * Serialize the canonical list query:
 * page pagination, structured sorters/filters, and keyword search.
 */
export function buildListQuery(request: ListQueryRequest): URLSearchParams {
  const qs = new URLSearchParams();

  if (request.page != null) qs.set("pagination[page]", String(request.page));
  if (request.pageSize != null) {
    qs.set("pagination[pageSize]", String(request.pageSize));
  }

  if (request.q) qs.set("q", request.q);

  (request.sorters ?? []).forEach((sorter, index) => {
    qs.set(`sorters[${index}][field]`, sorter.field);
    qs.set(`sorters[${index}][order]`, sorter.order);
  });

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
      appendFilter(
        qs,
        filterIndex++,
        field,
        contains ? "contains" : "eq",
        value,
      );
    }
  }

  return qs;
}

export function buildListQueryString(request: ListQueryRequest): string {
  const text = buildListQuery(request).toString();
  return text ? `?${text}` : "";
}
