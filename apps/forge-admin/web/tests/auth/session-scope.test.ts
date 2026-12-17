import { describe, expect, it } from "vitest";
import { sessionScopeTenantId } from "@/core/auth/session-scope";

describe("sessionScopeTenantId", () => {
  it("reads the explicit tenant binding", () => {
    expect(
      sessionScopeTenantId({
        tenant_binding: { kind: "tenant", tenant_id: "t1" },
      }),
    ).toBe("t1");
  });

  it("ignores a flat tenant id: the session endpoint never emits one", () => {
    expect(sessionScopeTenantId({ tenant_id: "t1" })).toBeUndefined();
    expect(sessionScopeTenantId({ tenant_binding: { kind: "global" }, tenant_id: "t1" })).toBe(
      undefined,
    );
  });

  it("keeps two bindings apart", () => {
    expect(
      sessionScopeTenantId({ tenant_binding: { kind: "tenant", tenant_id: "t1" } }),
    ).not.toBe(
      sessionScopeTenantId({ tenant_binding: { kind: "tenant", tenant_id: "t2" } }),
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
  });
});
