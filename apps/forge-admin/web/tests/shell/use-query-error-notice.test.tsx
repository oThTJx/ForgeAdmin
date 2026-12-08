import { renderHook } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { useQueryErrorNotice } from "../../src/shell/use-query-error-notice";

describe("useQueryErrorNotice", () => {
  it("notifies once per query error", () => {
    const notify = vi.fn();
    const first = new Error("offline");
    const { rerender } = renderHook(
      ({ error }: { error: unknown }) => useQueryErrorNotice(error, notify),
      { initialProps: { error: first } },
    );

    rerender({ error: first });
    expect(notify).toHaveBeenCalledTimes(1);

    rerender({ error: new Error("still offline") });
    expect(notify).toHaveBeenCalledTimes(2);
  });
});
