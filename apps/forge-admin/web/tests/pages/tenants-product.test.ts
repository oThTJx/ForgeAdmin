import { describe, expect, it } from "vitest";
import { buildTenantPayload } from "../../src/modules/system/tenants/payload";

describe("tenant product payload", () => {
  it("sends product_id in multi mode", () => {
    expect(
      buildTenantPayload(
        { name: " T ", status: "active", product_id: "commerce.suite" },
        "multi",
      ),
    ).toMatchObject({ name: "T", product_id: "commerce.suite" });
  });

  it("sends null in single mode", () => {
    expect(
      buildTenantPayload({ name: "T", status: "active" }, "single"),
    ).toMatchObject({ product_id: null });
  });
});
