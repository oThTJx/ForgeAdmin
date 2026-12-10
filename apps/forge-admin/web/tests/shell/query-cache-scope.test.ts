import { QueryClient } from "@tanstack/react-query";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";

import {
  invalidateActiveQueries,
  registerQueryClient,
  unregisterQueryClient,
} from "@/runtime/query-cache";

/**
 * Tab lifecycle must not throw away page data.
 *
 * `QueryClient.clear()` was called on every refresh and every close. Because
 * keep-alive panes stay mounted, each of those wiped the cache for tabs the
 * user could not even see — they silently refetched, which is why switching
 * back to a tab often showed a spinner it did not need.
 */

const HERE = path.dirname(fileURLToPath(import.meta.url));
const TAB_CONTEXT = path.resolve(HERE, "../../src/runtime/tab-context.tsx");

describe("tab-driven cache invalidation", () => {
  it("keeps cached pages when refreshing the visible tab", () => {
    const client = new QueryClient();
    registerQueryClient(client);

    client.setQueryData(["resource", "system.users", { page: 1 }], { rows: [1] });
    client.setQueryData(["resource", "system.roles", { page: 1 }], { rows: [2] });
    client.setQueryData(["dashboard", "stats"], { ok: true });

    const before = client.getQueryCache().getAll().length;
    expect(before).toBe(3);

    invalidateActiveQueries();

    expect(client.getQueryCache().getAll().length).toBe(3);
    for (const query of client.getQueryCache().getAll()) {
      expect(query.state.isInvalidated).toBe(true);
    }

    unregisterQueryClient(client);
  });

  it("does not clear the cache from any tab lifecycle handler", () => {
    const source = fs.readFileSync(TAB_CONTEXT, "utf8");
    expect(source).not.toMatch(/clearQueryCache/);
    expect(source).toMatch(/invalidateActiveQueries/);
  });

  it("keeps clearQueryCache for logout only", () => {
    const provider = fs.readFileSync(
      path.resolve(HERE, "../../src/runtime/auth/auth-provider.tsx"),
      "utf8",
    );
    expect(provider).toMatch(/clearQueryCache/);
  });
});