import { describe, expect, it } from "vitest";
import { permissionParts } from "@/core/platform/permissions";
import type { Translator } from "@/core/platform/i18n";

const labels: Record<string, string> = {
  "users.title": "Users",
  "permissions.fullAccess": "Full access",
  "permissions.title": "Permissions",
  "permissions.actions.access": "View",
  "permissions.actions.update": "Edit",
  "permissions.actions.create": "Create",
  "permissions.actions.delete": "Delete",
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

  it("has no data-scope kind: scopes are role attributes, not codes", () => {
    // `*.scope.*` codes were removed from the catalogue (role `data_scope` owns
    // data range now); a leftover code degrades to a plain action label.
    expect(permissionParts("system.user.scope.dept", t)).toMatchObject({
      group: "Users",
      kind: "action",
    });
  });

  it("labels field permissions without exposing the whole code as the only text", () => {
    expect(permissionParts("system.user.field.internal_score", t)).toMatchObject({
      group: "Users",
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
