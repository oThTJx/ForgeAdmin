import { QueryClient } from "@tanstack/react-query";
import { describe, expect, it, vi } from "vitest";
import {
  invalidateAiConnectionTree,
  invalidateAiInvocations,
  invalidateAiModels,
  invalidateAiOverview,
  invalidateAiRoutes,
  invalidateAiUsage,
} from "../../src/modules/infra/ai/query";
import { adminQueryKeys } from "@/core/query/keys";

describe("adminQueryKeys.ai", () => {
  it("puts every filter into the query key", () => {
    expect(adminQueryKeys.ai.models({ operation: "chat" })).not.toEqual(
      adminQueryKeys.ai.models({ operation: "embedding" }),
    );
    expect(adminQueryKeys.ai.models({ connection_id: "openai" })).toEqual(
      adminQueryKeys.ai.models({ connection_id: "openai" }),
    );
    expect(adminQueryKeys.ai.routes({ owner: "assistant" })).not.toEqual(
      adminQueryKeys.ai.routes({ owner: "platform" }),
    );
    expect(
      adminQueryKeys.ai.invocations({ route: "assistant.operator.chat", pageSize: 20 }),
    ).toEqual(
      adminQueryKeys.ai.invocations({ route: "assistant.operator.chat", pageSize: 20 }),
    );
    expect(adminQueryKeys.ai.usage({ from: "2026-01-01", to: "2026-01-31" })).not.toEqual(
      adminQueryKeys.ai.usage({ from: "2026-02-01", to: "2026-02-28" }),
    );
    expect(adminQueryKeys.ai.credentials("openai")).not.toEqual(
      adminQueryKeys.ai.credentials("anthropic"),
    );
  });

  it("invalidates the smallest relevant key for mutations", async () => {
    const client = new QueryClient();
    const spy = vi.spyOn(client, "invalidateQueries");

    await invalidateAiOverview(client);
    expect(spy).toHaveBeenLastCalledWith({
      queryKey: adminQueryKeys.ai.overview(),
    });

    spy.mockClear();
    await invalidateAiConnectionTree(client, "openai");
    expect(spy).toHaveBeenCalledWith({
      queryKey: adminQueryKeys.ai.connections(),
    });
    expect(spy).toHaveBeenCalledWith({
      queryKey: adminQueryKeys.ai.connection("openai"),
    });
    expect(spy).toHaveBeenCalledWith({
      queryKey: adminQueryKeys.ai.credentials("openai"),
    });

    spy.mockClear();
    await invalidateAiModels(client, { operation: "chat" });
    expect(spy).toHaveBeenCalledWith({
      queryKey: adminQueryKeys.ai.models({ operation: "chat" }),
    });

    spy.mockClear();
    await invalidateAiRoutes(client, { owner: "assistant" });
    expect(spy).toHaveBeenCalledWith({
      queryKey: adminQueryKeys.ai.routes({ owner: "assistant" }),
    });

    spy.mockClear();
    await invalidateAiInvocations(client, { route: "support.reply" });
    expect(spy).toHaveBeenCalledWith({
      queryKey: adminQueryKeys.ai.invocations({ route: "support.reply" }),
    });

    spy.mockClear();
    await invalidateAiUsage(client, { tenant_id: "t1" });
    expect(spy).toHaveBeenCalledWith({
      queryKey: adminQueryKeys.ai.usage({ tenant_id: "t1" }),
    });
  });

  it("keeps filtered keys distinct so stale responses cannot overwrite a newer filter", () => {
    const older = adminQueryKeys.ai.invocations({ route: "a", pageSize: 10 });
    const newer = adminQueryKeys.ai.invocations({ route: "b", pageSize: 10 });
    expect(older).not.toEqual(newer);

    const cache = new Map<string, string>();
    cache.set(JSON.stringify(older), "stale-a");
    cache.set(JSON.stringify(newer), "fresh-b");
    expect(cache.get(JSON.stringify(older))).toBe("stale-a");
    expect(cache.get(JSON.stringify(newer))).toBe("fresh-b");
  });
});
