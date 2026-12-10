import { QueryClient } from "@tanstack/react-query";
import { describe, expect, it } from "vitest";
import {
  pruneListPages,
  resourceListKey,
  resourceListPrefix,
} from "@/core/query/resource-keys";

describe("pruneListPages", () => {
  it("keeps at most the current page after many page flips", () => {
    const client = new QueryClient();
    const resourceId = "users";
    let keep = resourceListKey(resourceId, {
      page: 1,
      pageSize: 20,
      tree: false,
    });

    for (let page = 1; page <= 10; page += 1) {
      keep = resourceListKey(resourceId, {
        page,
        pageSize: 20,
        tree: false,
      });
      client.setQueryData(keep, { rows: [], total: 0 });
      pruneListPages(client, resourceId, keep);
    }

    const remaining = client
      .getQueryCache()
      .findAll({ queryKey: resourceListPrefix(resourceId) });
    expect(remaining.length).toBeLessThanOrEqual(2);
    expect(remaining).toHaveLength(1);
    expect(remaining[0]?.queryKey).toEqual(keep);
  });
});
