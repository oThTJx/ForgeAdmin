import { describe, expect, it } from "vitest";
import adminSchema from "@/spec/admin-schema.json";
import {
  deriveResources,
  type AdminSchemaArtifact,
} from "@/admin/resources/derive";
import {
  I18N_NAMESPACE_ALIAS,
  RESOURCE_OVERRIDES,
} from "@/admin/resources/overrides";
import { dictionaries } from "@/admin/shell/i18n";

function lookup(dict: unknown, key: string): unknown {
  return key.split(".").reduce<unknown>((node, part) => {
    if (node && typeof node === "object" && part in (node as Record<string, unknown>)) {
      return (node as Record<string, unknown>)[part];
    }
    return undefined;
  }, dict);
}

function aliasKey(resourceId: string, suffix: string): string {
  const ns = I18N_NAMESPACE_ALIAS[resourceId] ?? resourceId;
  return `${ns}.${suffix}`;
}

describe("i18n coverage for schema-derived resources", () => {
  const derived = deriveResources(
    adminSchema as AdminSchemaArtifact,
    RESOURCE_OVERRIDES,
  );

  it("has title and field labels in zh-CN and en-US", () => {
    const missing: string[] = [];
    for (const resource of derived) {
      const untranslated = new Set(resource.untranslated);
      const titleKey = resource.titleKey.includes(".")
        ? resource.titleKey
        : aliasKey(resource.id, "title");
      for (const locale of ["zh-CN", "en-US"] as const) {
        if (typeof lookup(dictionaries[locale], titleKey) !== "string") {
          missing.push(`${locale}:${titleKey}`);
        }
      }
      for (const col of resource.columns) {
        if (col.hideInTable && col.hideInForm) continue;
        if (untranslated.has(col.key)) continue;
        // Overrides may already store a full i18n path (e.g. users.username).
        const key = col.labelKey.includes(".") && !col.labelKey.startsWith(`${resource.id}.`)
          ? col.labelKey
          : aliasKey(
              resource.id,
              col.labelKey.startsWith(`${resource.id}.`)
                ? col.labelKey.slice(resource.id.length + 1)
                : col.key,
            );
        for (const locale of ["zh-CN", "en-US"] as const) {
          if (typeof lookup(dictionaries[locale], key) !== "string") {
            missing.push(`${locale}:${key}`);
          }
        }
      }
    }
    expect(missing, `missing i18n keys:\n${missing.join("\n")}`).toEqual([]);
  });
});
