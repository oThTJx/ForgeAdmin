import { afterEach, describe, expect, it, vi } from "vitest";
import {
  clearResourceCache,
  invalidateResourceCache,
  readResourceCache,
  RESOURCE_CACHE_MAX_ENTRIES,
  RESOURCE_CACHE_TTL_MS,
  resourceCacheSize,
  writeResourceCache,
} from "../../src/shell/resource-cache";

describe("resource-cache", () => {
  afterEach(() => {
    clearResourceCache();
    vi.useRealTimers();
  });

  it("returns null for missing keys", () => {
    expect(readResourceCache("missing")).toBeNull();
  });

  it("round-trips values until TTL expires", () => {
    vi.useFakeTimers();
    writeResourceCache("sessions:list", { data: [{ id: "1" }] });
    expect(readResourceCache<{ data: { id: string }[] }>("sessions:list")?.data.data[0].id).toBe(
      "1",
    );

    vi.advanceTimersByTime(RESOURCE_CACHE_TTL_MS + 1);
    expect(readResourceCache("sessions:list")).toBeNull();
  });

  it("invalidates by exact key and by prefix", () => {
    writeResourceCache("admin/users?a=1", { data: [], total: 0 });
    writeResourceCache("admin/users?a=2", { data: [], total: 1 });
    writeResourceCache("sessions:list", { data: [] });

    invalidateResourceCache("admin/users");
    expect(readResourceCache("admin/users?a=1")).toBeNull();
    expect(readResourceCache("admin/users?a=2")).toBeNull();
    expect(readResourceCache("sessions:list")).not.toBeNull();

    invalidateResourceCache("sessions:list");
    expect(readResourceCache("sessions:list")).toBeNull();
  });

  it("evicts least-recently-used entries when over capacity", () => {
    for (let i = 0; i < RESOURCE_CACHE_MAX_ENTRIES; i += 1) {
      writeResourceCache(`k:${i}`, i);
    }
    expect(readResourceCache("k:0")?.data).toBe(0);
    writeResourceCache("k:overflow", "x");
    expect(resourceCacheSize()).toBe(RESOURCE_CACHE_MAX_ENTRIES);
    expect(readResourceCache("k:1")).toBeNull();
    expect(readResourceCache("k:0")?.data).toBe(0);
    expect(readResourceCache("k:overflow")?.data).toBe("x");
  });
});
