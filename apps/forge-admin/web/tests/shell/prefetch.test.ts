import { describe, expect, it, vi } from "vitest";
import { createPrefetcher } from "../../src/shell/prefetch";

describe("createPrefetcher", () => {
  it("loads a page chunk once even when intent fires repeatedly", async () => {
    const load = vi.fn(async () => ({ default: () => null }));
    const { prefetch } = createPrefetcher({ "system.users": load });

    prefetch("system.users");
    prefetch("system.users");
    await Promise.resolve();

    expect(load).toHaveBeenCalledTimes(1);
  });

  it("ignores unknown component keys", () => {
    const { prefetch } = createPrefetcher({});
    expect(() => prefetch("missing.key")).not.toThrow();
    expect(() => prefetch(null)).not.toThrow();
  });

  it("can retry after a failed chunk load", async () => {
    const load = vi
      .fn<() => Promise<unknown>>()
      .mockRejectedValueOnce(new Error("offline"))
      .mockResolvedValue({ default: () => null });
    const { prefetch } = createPrefetcher({ dashboard: load });

    prefetch("dashboard");
    await Promise.resolve();
    await Promise.resolve();
    prefetch("dashboard");
    await Promise.resolve();

    expect(load).toHaveBeenCalledTimes(2);
  });
});
