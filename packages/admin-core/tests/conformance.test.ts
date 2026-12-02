import { describe, expect, it } from "vitest";
import { runAdminProviderConformance } from "../../admin-spec/tests/conformance";
import {
  coreConformanceFactory,
  expectRejects,
} from "./conformance-harness";

describe("admin-core conformance", () => {
  it("passes the Admin provider contract", async () => {
    await runAdminProviderConformance(coreConformanceFactory, {
      equal: (actual, expected, message) =>
        expect(actual, message).toEqual(expected),
      deepEqual: (actual, expected, message) =>
        expect(actual, message).toEqual(expected),
      ok: (value, message) => expect(Boolean(value), message).toBe(true),
      rejects: expectRejects,
    });
  });
});
