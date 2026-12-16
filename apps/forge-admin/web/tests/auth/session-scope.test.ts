import { describe, expect, it } from "vitest";
import { sessionScopeTenantId } from "@/core/auth/session-scope";

describe("sessionScopeTenantId", () => {
  it("uses the explicit tenant binding first", () => {
    expect(
      sessionScopeTenantId({
        tenant_binding: { kind: "tenant", tenant_id: "t1" },
        tenant_id: "legacy",
      }),
    ).toBe("t1");
  });

  it("falls back to the flat tenant id when the binding is absent", () => {
    expect(sessionScopeTenantId({ tenant_id: "t1" })).toBe("t1");
    expect(sessionScopeTenantId({ tenant_binding: { kind: "global" }, tenant_id: "t1" })).toBe(
      "t1",
    );
  });

  it("reports no tenant for global or empty scopes", () => {
    expect(sessionScopeTenantId(undefined)).toBeUndefined();
    expect(sessionScopeTenantId(null)).toBeUndefined();
    expect(sessionScopeTenantId({})).toBeUndefined();
    expect(sessionScopeTenantId({ tenant_binding: { kind: "global" } })).toBeUndefined();
    expect(
      sessionScopeTenantId({ tenant_binding: { kind: "tenant", tenant_id: "   " } }),
    ).toBeUndefined();
    expect(sessionScopeTenantId({ tenant_id: "  " })).toBeUndefined();
  });
});
