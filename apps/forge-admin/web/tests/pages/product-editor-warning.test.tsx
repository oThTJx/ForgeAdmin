import { describe, expect, it } from "vitest";
import {
  cascadeConfirmText,
  editorWarning,
  effectiveMenuIds,
  governanceWarning,
  missingGovernanceMenus,
} from "../../src/modules/system/products/editor";

const apps = [
  {
    app_key: "platform",
    menus: [{ id: "system" }, { id: "system.users" }, { id: "system.roles" }],
  },
  { app_key: "mall", menus: [{ id: "mall" }, { id: "mall.orders" }] },
];

describe("missingGovernanceMenus", () => {
  it("reports nothing when both governance menus are present", () => {
    expect(missingGovernanceMenus(["system", "system.users", "system.roles"])).toEqual([]);
  });

  it("reports the user menu alone", () => {
    expect(missingGovernanceMenus(["system.roles", "mall"])).toEqual(["system.users"]);
  });

  it("reports the role menu alone", () => {
    expect(missingGovernanceMenus(["system.users"])).toEqual(["system.roles"]);
  });

  it("reports both when the ceiling carries neither", () => {
    expect(missingGovernanceMenus([])).toEqual(["system.users", "system.roles"]);
    expect(missingGovernanceMenus(["mall", "mall.orders"])).toEqual([
      "system.users",
      "system.roles",
    ]);
  });

  it("accepts any iterable of ids", () => {
    expect(missingGovernanceMenus(new Set(["system.users"]))).toEqual(["system.roles"]);
  });
});

describe("editorWarning", () => {
  it("stays silent when nothing is missing", () => {
    expect(editorWarning([])).toBeNull();
  });

  it("names the missing menus and the tenant consequence", () => {
    const text = editorWarning(["system.users", "system.roles"]);
    expect(text).not.toBeNull();
    expect(text).toContain("用户/角色管理");
    expect(text).toContain("租户");
    expect(text).toContain("system.users");
    expect(text).toContain("system.roles");
  });

  it("accepts a translator so the page can localize it", () => {
    const keys: string[] = [];
    const text = editorWarning(["system.roles"], (key, params) => {
      keys.push(key);
      return `translated:${params.menus}`;
    });
    expect(text).toBe("translated:system.roles");
    expect(keys).toEqual(["products.governanceWarning"]);
  });
});

describe("cascadeConfirmText", () => {
  it("carries the tenant and role counts", () => {
    const text = cascadeConfirmText({ tenant_count: 3, role_count: 5 });
    expect(text).toContain("3");
    expect(text).toContain("5");
    expect(text).toContain("租户");
    expect(text).toContain("角色");
    expect(text).toContain("会话");
  });

  it("falls back to zero for products without usage", () => {
    const text = cascadeConfirmText({});
    expect(text).toContain("0");
    expect(text).toContain("租户");
  });

  it("accepts a translator so the page can localize it", () => {
    const text = cascadeConfirmText({ tenant_count: 2, role_count: 4 }, (key) => `k:${key}`);
    expect(text).toBe("k:products.cascadeConfirm");
  });
});

describe("governanceWarning", () => {
  it("stays silent before any application is selected", () => {
    expect(governanceWarning("all", apps, [], {})).toBeNull();
  });

  it("warns when a full application set lacks governance menus", () => {
    expect(governanceWarning("all", apps, ["mall"], {})).toContain("system.users");
  });

  it("stays silent when the full ceiling keeps governance menus", () => {
    expect(governanceWarning("all", apps, ["platform"], {})).toBeNull();
  });

  it("follows the checked menus in explicit mode", () => {
    expect(
      governanceWarning("explicit", apps, ["platform"], { platform: ["system.users"] }),
    ).toContain("system.roles");
    expect(
      governanceWarning("explicit", apps, ["platform"], {
        platform: ["system.users", "system.roles"],
      }),
    ).toBeNull();
  });
});

describe("effectiveMenuIds", () => {
  it("takes every menu of the selected applications in all mode", () => {
    expect(effectiveMenuIds("all", apps, ["platform", "mall"], {})).toEqual([
      "system",
      "system.users",
      "system.roles",
      "mall",
      "mall.orders",
    ]);
  });

  it("takes only the checked menus in explicit mode", () => {
    expect(
      effectiveMenuIds("explicit", apps, ["platform", "mall"], {
        platform: ["system.users"],
        mall: ["mall.orders"],
      }),
    ).toEqual(["system.users", "mall.orders"]);
  });

  it("ignores unchecked applications and unknown keys", () => {
    expect(
      effectiveMenuIds("explicit", apps, ["mall"], { platform: ["system.roles"] }),
    ).toEqual([]);
    expect(effectiveMenuIds("all", apps, ["ghost"], {})).toEqual([]);
    expect(effectiveMenuIds("explicit", apps, ["mall"], {})).toEqual([]);
  });
});
