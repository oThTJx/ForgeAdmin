import { describe, expect, it } from "vitest";
import {
  applyRoleTemplate,
  dataScopeOptions,
  DEPLOYMENT_ROLE_TEMPLATE_IDS,
  isDeploymentRoleTemplate,
  isRoleRowReadOnly,
  isSystemRole,
  roleWriteBody,
} from "../../src/modules/system/roles/model";

const translate = (key: string) => key;

describe("roles model (shell-scoped, product-free)", () => {
  it("recognizes deployment templates including channel ops", () => {
    expect(DEPLOYMENT_ROLE_TEMPLATE_IDS).toContain("deploy.channel_ops");
    expect(isDeploymentRoleTemplate("deploy.channel_ops")).toBe(true);
    expect(isDeploymentRoleTemplate("r-support")).toBe(false);
  });

  it("never writes product_id", () => {
    const body = roleWriteBody(
      { name: " Ops ", data_scope: "dept", remark: "" },
      ["system.users"],
      { domain: "platform" },
    );
    expect(body).not.toHaveProperty("product_id");
    expect(body.name).toBe("Ops");
    expect(body.menu_ids).toEqual(["system.users"]);
  });

  it("keeps only system rows read-only", () => {
    expect(isSystemRole({ system: true })).toBe(true);
    expect(isRoleRowReadOnly({ system: true }, { domain: "platform" })).toBe(true);
    expect(isRoleRowReadOnly({ system: false }, { domain: "platform" })).toBe(false);
  });

  it("offers custom scope only to preserve existing rows", () => {
    expect(dataScopeOptions({ data_scope: "custom" }, translate).map((o) => o.value)).toContain(
      "custom",
    );
  });

  it("prefills template fields", () => {
    expect(
      applyRoleTemplate({
        name: "Channel ops",
        data_scope: "all",
        remark: "preset",
        menu_ids: ["settings.deployment"],
      }),
    ).toEqual({
      name: "Channel ops",
      data_scope: "all",
      remark: "preset",
      menuIds: ["settings.deployment"],
    });
  });
});
