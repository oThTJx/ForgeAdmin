import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { act, useMemo } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { RoleNode } from "@/core/crud/role-tree";
import {
  filterPermissionRows,
  useDeferredSearchKeyword,
} from "@/core/crud/fields/permission-codes";

function makeRows(count: number): RoleNode[] {
  return Array.from({ length: count }, (_, index) => ({
    id: `p${index}`,
    parent_id: index > 0 && index % 10 === 0 ? `p${index - 10}` : null,
    menu_type: index % 5 === 0 ? "dir" : index % 5 === 1 ? "button" : "menu",
    title: `Perm ${index}`,
    title_i18n: { "zh-CN": `权限${index}`, "en-US": `Perm ${index}` },
    permission: index % 5 === 1 ? `resource.${index}.read` : null,
    sort: index,
    enabled: true,
  }));
}

function PermissionSearchHarness({
  rows,
  onFilter,
}: {
  rows: RoleNode[];
  onFilter: (keyword: string) => void;
}) {
  const { keyword, setKeyword, deferredKeyword } = useDeferredSearchKeyword();
  const byId = useMemo(() => new Map(rows.map((row) => [row.id, row])), [rows]);
  useMemo(() => {
    onFilter(deferredKeyword);
    return filterPermissionRows(rows, byId, deferredKeyword, "en-US");
  }, [byId, deferredKeyword, onFilter, rows]);

  return (
    <input
      aria-label="permission-search"
      value={keyword}
      onChange={(event) => setKeyword(event.target.value)}
    />
  );
}

describe("filterPermissionRows", () => {
  it("filters 300 nodes across 10 needles under 20ms", () => {
    const rows = makeRows(300);
    const byId = new Map(rows.map((row) => [row.id, row]));
    const needles = "abcdefghij".split("");
    const started = performance.now();
    for (const ch of needles) {
      filterPermissionRows(rows, byId, ch, "en-US");
    }
    expect(performance.now() - started).toBeLessThan(20);
  });
});

describe("permission search scheduling", () => {
  afterEach(() => {
    cleanup();
    vi.useRealTimers();
  });

  it("coalesces filter commits so 10 keystrokes do not each rebuild", () => {
    vi.useFakeTimers();
    const rows = makeRows(300);
    const onFilter = vi.fn();

    render(<PermissionSearchHarness rows={rows} onFilter={onFilter} />);
    onFilter.mockClear();

    const input = screen.getByLabelText("permission-search");
    let value = "";
    for (const ch of "codesearch") {
      value += ch;
      fireEvent.change(input, { target: { value } });
    }

    expect(onFilter).not.toHaveBeenCalled();

    act(() => {
      vi.advanceTimersByTime(100);
    });

    expect(onFilter.mock.calls.length).toBeGreaterThan(0);
    expect(onFilter.mock.calls.length).toBeLessThanOrEqual(2);
    expect(onFilter.mock.calls.at(-1)?.[0]).toBe("codesearch");
  });
});
