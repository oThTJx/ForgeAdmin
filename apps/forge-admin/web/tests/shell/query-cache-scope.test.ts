import { QueryClient, QueryObserver } from "@tanstack/react-query";
import { afterEach, describe, expect, it } from "vitest";

import {
  clearQueryCache,
  invalidateActiveQueries,
  invalidateTabQueries,
  registerQueryClient,
  unregisterQueryClient,
} from "@/runtime/query-cache";

/**
 * Tab lifecycle must not throw away page data.
 *
 * `QueryClient.clear()` used to run on every refresh and every close, so every
 * keep-alive pane refetched behind the user's back. Refreshing now invalidates
 * only the queries that currently have an observer, and clearing is reserved
 * for logout.
 *
 * These tests drive the cache directly. An earlier version grepped the source
 * of tab-context.tsx for a function name, which failed the moment the call site
 * was renamed even though behaviour was unchanged.
 */

let client: QueryClient | null = null;

function makeClient(): QueryClient {
  const next = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  client = next;
  registerQueryClient(next);
  return next;
}

afterEach(() => {
  if (client) {
    unregisterQueryClient(client);
    client.clear();
    client = null;
  }
});

describe("tab-driven cache invalidation", () => {
  it("keeps the cached data in place when refreshing", () => {
    const cache = makeClient();
    cache.setQueryData(["resource", "system.users", { page: 1 }], { rows: [1] });
    cache.setQueryData(["resource", "system.roles", { page: 1 }], { rows: [2] });
    cache.setQueryData(["dashboard", "stats"], { ok: true });

    expect(cache.getQueryCache().getAll()).toHaveLength(3);

    invalidateActiveQueries();

    expect(cache.getQueryCache().getAll()).toHaveLength(3);
    expect(cache.getQueryData(["dashboard", "stats"])).toEqual({ ok: true });
  });

  it("only invalidates queries that have an observer", () => {
    const cache = makeClient();
    cache.setQueryData(["visible"], { rows: [] });
    cache.setQueryData(["hidden"], { rows: [] });

    const observer = new QueryObserver(cache, { queryKey: ["visible"] });
    const unsubscribe = observer.subscribe(() => undefined);

    invalidateActiveQueries();

    const state = (key: string) =>
      cache.getQueryCache().find({ queryKey: [key] })?.state.isInvalidated;

    expect(state("visible")).toBe(true);
    expect(state("hidden")).toBe(false);
    expect(cache.getQueryCache().getAll()).toHaveLength(2);

    unsubscribe();
  });

  it("routes tab refresh through the same non-destructive path", () => {
    const cache = makeClient();
    cache.setQueryData(["resource", "system.users", { page: 1 }], { rows: [1] });

    invalidateTabQueries("/system/users");

    expect(cache.getQueryCache().getAll()).toHaveLength(1);
    expect(cache.getQueryData(["resource", "system.users", { page: 1 }])).toEqual({
      rows: [1],
    });
  });

  it("keeps clearing reserved for logout", () => {
    const cache = makeClient();
    cache.setQueryData(["resource", "system.users", { page: 1 }], { rows: [1] });

    clearQueryCache();

    expect(cache.getQueryCache().getAll()).toHaveLength(0);
  });
});