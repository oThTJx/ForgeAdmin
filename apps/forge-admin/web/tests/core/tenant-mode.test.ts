import { describe, expect, it } from "vitest";
import {
  effectiveTenantForRequest,
  resolveTenantUiPolicy,
  SINGLE_TENANT_ID,
} from "@/core/auth/tenant-mode";
import type { Identity } from "@/core/platform/types";

function identity(partial: Partial<Identity>): Identity {
  return partial;
}

describe("tenant ui policy", () => {
  it("stamps default and hides controls in single mode", () => {
    const policy = resolveTenantUiPolicy(
      identity({ tenant_mode: "single", permissions: ["*"], attrs: { tenant: "t1" } }),
    );
    expect(policy.showTenantControls).toBe(false);
    expect(policy.implicitTenantId).toBe(SINGLE_TENANT_ID);
    expect(effectiveTenantForRequest(policy, "t1")).toBe(SINGLE_TENANT_ID);
  });

  it("stamps session tenant for non-platform operators in multi mode", () => {
    const policy = resolveTenantUiPolicy(
      identity({
        tenant_mode: "multi",
        permissions: ["ai.route.write"],
        attrs: { tenant: "t1" },
      }),
    );
    expect(policy.showTenantControls).toBe(false);
    expect(policy.implicitTenantId).toBe("t1");
    expect(effectiveTenantForRequest(policy, "t2")).toBe("t1");
  });

  it("lets platform admins choose tenant in multi mode", () => {
    const policy = resolveTenantUiPolicy(
      identity({
        tenant_mode: "multi",
        permissions: ["*"],
        attrs: { tenant: "default" },
      }),
    );
    expect(policy.showTenantControls).toBe(true);
    expect(effectiveTenantForRequest(policy, "t2")).toBe("t2");
    expect(effectiveTenantForRequest(policy, "  ")).toBeUndefined();
  });
});
