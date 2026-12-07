import { describe, expect, it } from "vitest";
import { TABLE_LOADING_DELAY_MS, tableLoading } from "../../src/shell/table-loading";

describe("tableLoading", () => {
  it("stays off when nothing is loading or rows already exist", () => {
    expect(tableLoading(false, false)).toBe(false);
    expect(tableLoading(true, true)).toBe(false);
  });

  it("defers the spin indicator on a cold empty load", () => {
    expect(tableLoading(true, false)).toEqual({
      spinning: true,
      delay: TABLE_LOADING_DELAY_MS,
    });
  });
});
