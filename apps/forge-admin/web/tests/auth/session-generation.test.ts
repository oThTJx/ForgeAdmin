import { afterEach, describe, expect, it } from "vitest";
import {
  bumpSessionGeneration,
  readSessionGeneration,
  subscribeSessionGeneration,
} from "@/core/auth/session-generation";

describe("session-generation", () => {
  afterEach(() => {
    try {
      sessionStorage.clear();
      localStorage.clear();
    } catch {
      /* ignore */
    }
  });

  it("bumps and reads a generation token", () => {
    const first = bumpSessionGeneration();
    expect(first).toBeTruthy();
    expect(readSessionGeneration()).toBe(first);
    const second = bumpSessionGeneration();
    expect(second).not.toBe(first);
    expect(readSessionGeneration()).toBe(second);
  });

  it("notifies subscribers on storage events from other tabs", () => {
    const seen: string[] = [];
    const stop = subscribeSessionGeneration((generation) => {
      seen.push(generation);
    });
    window.dispatchEvent(
      new StorageEvent("storage", {
        key: "forge_session_generation",
        newValue: "gen-other-tab",
      }),
    );
    expect(seen).toEqual(["gen-other-tab"]);
    stop();
  });
});
