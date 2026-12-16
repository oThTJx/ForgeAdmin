import { describe, expect, it } from "vitest";
import { shouldShowTenantSwitcher } from "@/layout/TenantSwitcher";

describe("tenant-switcher visibility", () => {
  it("hides for the platform domain", () => {
    expect(
      shouldShowTenantSwitcher({
        domain: "platform",
        memberships: [
          { tenant_id: "t1" },
          { tenant_id: "t2" },
        ],
      }),
    ).toBe(false);
  });

  it("hides for a single tenant membership", () => {
    expect(
      shouldShowTenantSwitcher({ domain: "tenant", memberships: [{ tenant_id: "t1" }] }),
    ).toBe(false);
  });

  it("shows for a tenant-domain multi-membership user", () => {
    expect(
      shouldShowTenantSwitcher({
        domain: "tenant",
        memberships: [{ tenant_id: "t1" }, { tenant_id: "t2" }],
      }),
    ).toBe(true);
  });
});
