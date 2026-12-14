import { afterEach, describe, expect, it } from "vitest";
import {
  ADMIN_TENANT_HEADER,
  adminTenantHeaders,
  getAdminTenantContext,
  setAdminTenantContext,
} from "@/core/auth/tenant-context";

describe("admin tenant context", () => {
  afterEach(() => {
    setAdminTenantContext(undefined);
    localStorage.clear();
  });

  it("stores and clears the selected tenant and sends it as a header", () => {
    setAdminTenantContext("  tenant-b ");
    expect(getAdminTenantContext()).toBe("tenant-b");
    expect(adminTenantHeaders()).toEqual({ [ADMIN_TENANT_HEADER]: "tenant-b" });

    setAdminTenantContext("");
    expect(getAdminTenantContext()).toBeUndefined();
    expect(adminTenantHeaders()).toEqual({});
    expect(localStorage.getItem("forge.admin.tenant")).toBeNull();
  });
});
