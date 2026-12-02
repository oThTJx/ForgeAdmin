import { describe, expect, it } from "vitest";
import {
  runAdminProviderConformance,
  type ConformanceFactory,
} from "../../admin-spec/tests/conformance";
import { createApp } from "vue";
import { installAdminVue } from "../src/index";
import {
  createCoreConformanceHarness,
  expectRejects,
} from "../../admin-core/tests/conformance-harness";

const vueFactory: ConformanceFactory = ({
  fetchImpl,
  baseUrl,
  onUnauthorized,
}) => {
  const app = createApp({ render: () => null });
  const services = installAdminVue(app, {
    clientOptions: { fetchImpl, baseUrl, onUnauthorized },
  });
  return createCoreConformanceHarness(services.client);
};

describe("admin-vue conformance", () => {
  it("passes the Admin provider contract", async () => {
    await runAdminProviderConformance(vueFactory, {
      equal: (actual, expected, message) =>
        expect(actual, message).toEqual(expected),
      deepEqual: (actual, expected, message) =>
        expect(actual, message).toEqual(expected),
      ok: (value, message) => expect(Boolean(value), message).toBe(true),
      rejects: expectRejects,
    });
  });
});
