import { describe, expect, it } from "vitest";
import { runAdminProviderConformance } from "../spec/conformance";
import {
  coreConformanceFactory,
  expectRejects,
} from "./conformance-harness";

describe("admin runtime conformance", () => {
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
