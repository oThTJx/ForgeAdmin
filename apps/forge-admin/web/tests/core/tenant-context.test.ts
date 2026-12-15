import { afterEach, describe, expect, it } from "vitest";
import {
  getAdminTenantContext,
  setAdminTenantContext,
} from "@/core/auth/tenant-context";

describe("admin tenant context", () => {
  afterEach(() => {
    setAdminTenantContext(undefined);
    localStorage.clear();
  });

  it("stores and clears the selected tenant for UI only (no request headers)", () => {
    setAdminTenantContext("  tenant-b ");
    expect(getAdminTenantContext()).toBe("tenant-b");
    expect(localStorage.getItem("forge.admin.tenant")).toBe("tenant-b");

    setAdminTenantContext("");
    expect(getAdminTenantContext()).toBeUndefined();
    expect(localStorage.getItem("forge.admin.tenant")).toBeNull();
  });
});
