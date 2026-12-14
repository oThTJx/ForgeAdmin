import { describe, expect, it } from "vitest";
import {
  effectiveTenantForRequest,
  resolveTenantUiPolicy,
} from "@/core/auth/tenant-mode";
import type { Identity } from "@/core/platform/types";

function identity(partial: Partial<Identity>): Identity {
  return partial;
}

describe("tenant ui policy", () => {
  it("hides controls when host mode is off", () => {
    const policy = resolveTenantUiPolicy(
      identity({ tenant_mode: "off", permissions: ["*"], attrs: { tenant: "t1" } }),
    );
    expect(policy.showTenantControls).toBe(false);
    expect(effectiveTenantForRequest(policy, "t1")).toBeUndefined();
  });

  it("stamps session tenant for non-platform operators in required mode", () => {
    const policy = resolveTenantUiPolicy(
      identity({
        tenant_mode: "required",
        permissions: ["ai.route.write"],
        attrs: { tenant: "t1" },
      }),
    );
    expect(policy.showTenantControls).toBe(false);
    expect(policy.implicitTenantId).toBe("t1");
    expect(effectiveTenantForRequest(policy, "t2")).toBe("t1");
  });

  it("lets platform admins choose tenant in required mode", () => {
    const policy = resolveTenantUiPolicy(
      identity({
        tenant_mode: "required",
        permissions: ["*"],
        attrs: { tenant: "default" },
      }),
    );
    expect(policy.showTenantControls).toBe(true);
    expect(effectiveTenantForRequest(policy, "t2")).toBe("t2");
    expect(effectiveTenantForRequest(policy, "  ")).toBeUndefined();
  });
});
