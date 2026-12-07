import { renderHook } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { usePolling } from "../../src/shell/use-polling";

describe("usePolling", () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  it("only polls while enabled", () => {
    const task = vi.fn();
    const { rerender } = renderHook(
      ({ enabled }: { enabled: boolean }) => usePolling(task, 1000, enabled),
      { initialProps: { enabled: false } },
    );

    vi.advanceTimersByTime(3000);
    expect(task).not.toHaveBeenCalled();

    rerender({ enabled: true });
    vi.advanceTimersByTime(3000);
    expect(task).toHaveBeenCalledTimes(3);

    rerender({ enabled: false });
    vi.advanceTimersByTime(3000);
    expect(task).toHaveBeenCalledTimes(3);
  });

  it("keeps one timer when the callback identity changes", () => {
    const first = vi.fn();
    const second = vi.fn();
    const { rerender } = renderHook(
      ({ task }: { task: () => void }) => usePolling(task, 1000, true),
      { initialProps: { task: first } },
    );

    vi.advanceTimersByTime(500);
    rerender({ task: second });
    vi.advanceTimersByTime(1000);

    expect(first).not.toHaveBeenCalled();
    expect(second).toHaveBeenCalledTimes(1);
  });
});
