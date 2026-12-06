import { describe, expect, it } from "vitest";
import { permissionParts } from "@/admin/shell/permissions";
import type { Translator } from "@/admin/shell/i18n";

const labels: Record<string, string> = {
  "users.title": "Users",
  "orders.title": "Orders",
  "permissions.fullAccess": "Full access",
  "permissions.title": "Permissions",
  "permissions.actions.access": "View",
  "permissions.actions.update": "Edit",
  "permissions.actions.create": "Create",
  "permissions.actions.delete": "Delete",
  "permissions.scope.dept": "Department records",
  "permissions.scope.all": "All records",
  "permissions.field": "Field: {{field}}",
};

const t: Translator = (key, vars) => {
  const template = labels[key] ?? key;
  return template.replace(/\{\{(\w+)\}\}/g, (_, name: string) =>
    String(vars?.[name] ?? ""),
  );
};

describe("permission presentation", () => {
  it("turns action codes into resource and action labels", () => {
    expect(permissionParts("system.user.update", t)).toMatchObject({
      group: "Users",
      label: "Edit",
      kind: "action",
    });
  });

  it("separates data scopes from ordinary actions", () => {
    expect(permissionParts("orders.scope.dept", t)).toMatchObject({
      group: "Orders",
      label: "Department records",
      kind: "scope",
    });
  });

  it("labels field permissions without exposing the whole code as the only text", () => {
    expect(permissionParts("orders.field.internal_score", t)).toMatchObject({
      group: "Orders",
      label: "Field: internal_score",
      kind: "field",
    });
  });

  it("keeps the global wildcard understandable", () => {
    expect(permissionParts("*", t)).toMatchObject({
      group: "Permissions",
      label: "Full access",
      kind: "wildcard",
    });
  });
});
