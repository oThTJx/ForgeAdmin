import { describe, expect, it } from "vitest";
import { buildTenantPayload } from "../../src/modules/console/tenants/payload";

describe("tenant product payload", () => {
  it("sends product_ids in multi mode", () => {
    expect(
      buildTenantPayload(
        { name: " T ", status: "active", product_ids: ["commerce.suite"] },
        "multi",
      ),
    ).toMatchObject({ name: "T", product_ids: ["commerce.suite"] });
  });

  it("sends null in single mode", () => {
    expect(
      buildTenantPayload({ name: "T", status: "active" }, "single"),
    ).toMatchObject({ product_ids: [] });
  });
});
