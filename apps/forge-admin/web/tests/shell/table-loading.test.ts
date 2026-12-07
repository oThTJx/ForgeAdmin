import { describe, expect, it } from "vitest";
import { TABLE_LOADING_DELAY_MS, tableLoading } from "../../src/shell/table-loading";

describe("tableLoading", () => {
  it("stays off when nothing is loading", () => {
    expect(tableLoading(false)).toBe(false);
  });

  it("defers the spin indicator for every non-silent table load", () => {
    expect(tableLoading(true)).toEqual({
      spinning: true,
      delay: TABLE_LOADING_DELAY_MS,
    });
  });

  it("lets a pending cell skeleton own the loading state without a second spinner", () => {
    expect(tableLoading(true, true)).toBe(false);
  });
});
