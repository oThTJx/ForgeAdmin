import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";
import { CONSOLE_KEYS, deriveActiveKeys } from "../../scripts/sku-active-keys.mjs";
import { stripCfgFeatureItems } from "../../scripts/rust-cfg-strip.mjs";
import { ACTIVE_COMPONENT_KEYS } from "@/spec/active-keys";

interface SchemaResource {
  id: string;
  [key: string]: unknown;
}

interface SchemaDoc {
  resources: SchemaResource[];
  slots?: Array<Record<string, unknown>>;
  compiled_modules?: string[];
  compiled_features?: string[];
}

const schemaPath = join(
  dirname(fileURLToPath(import.meta.url)),
  "../../src/spec/admin-schema.json",
);
const platformDoc = JSON.parse(readFileSync(schemaPath, "utf8")) as SchemaDoc;

const CONSOLE_RESOURCES = new Set(["system.tenants", "system.menus"]);
const CRM_RESOURCES = new Set([
  "activities",
  "contacts",
  "customers",
  "opportunities",
  "products",
]);

/** Commerce SKU fixture: base + commerce + payments + member, no console/crm/ai. */
const commerceDoc: SchemaDoc = {
  ...platformDoc,
  resources: platformDoc.resources.filter(
    (resource) =>
      !CONSOLE_RESOURCES.has(resource.id) &&
      !CRM_RESOURCES.has(resource.id) &&
      !resource.id.startsWith("ai_"),
  ),
  compiled_features: [
    "profile-health",
    "profile-worker",
    "module-mall",
    "module-cms",
    "module-distribution",
    "module-payment",
    "payment-wechat",
    "payment-alipay",
    "member",
  ],
  compiled_modules: [
    "forge.module.cms",
    "forge.module.distribution",
    "forge.module.health",
    "forge.module.integrations",
    "forge.module.mall",
    "forge.module.member",
    "forge.module.messaging",
    "forge.module.payment",
    "forge.module.settings",
    "forge.module.storage",
    "forge.module.system",
    "forge.module.task",
    "forge.module.worker",
  ],
};

describe("SKU active keys", () => {
  it("keeps the full platform set (console + CRM + AI included)", () => {
    const keys = deriveActiveKeys(platformDoc);
    expect(keys).toEqual([...ACTIVE_COMPONENT_KEYS].sort((a, b) => a.localeCompare(b)));
    for (const key of CONSOLE_KEYS) {
      expect(keys).toContain(key);
    }
    expect(keys).toContain("biz.crm.workbench");
    expect(keys).toContain("system.infra.ai.overview");
  });

  it("omits console, CRM and AI pages for the commerce product SKU", () => {
    const keys = deriveActiveKeys(commerceDoc);
    for (const key of CONSOLE_KEYS) {
      expect(keys).not.toContain(key);
    }
    expect(keys).not.toContain("biz.crm.workbench");
    expect(keys).not.toContain("system.infra.ai.overview");
    expect(keys).not.toContain("system.infra.ai.connections");
    // Compiled product modules and member (payer.auth provider) stay active.
    expect(keys).toContain("member.users");
    expect(keys).toContain("biz.mall");
    expect(keys).toContain("content.cms");
    expect(keys).toContain("biz.distribution");
    expect(keys).toContain("system.infra.payment");
    expect(keys).toContain("system.infra.payment.operations");
  });

  it("fails closed when the schema artifact lacks the compiled SKU signal", () => {
    expect(() => deriveActiveKeys({ resources: [] })).toThrow(/compiled_modules/);
  });

  it("strips cfg-gated console menu seeds when the SKU excludes platform-console", () => {
    const systemLibPath = join(
      dirname(fileURLToPath(import.meta.url)),
      "../../../../../crates/modules/platform/forge-module-system/src/lib.rs",
    );
    const source = readFileSync(systemLibPath, "utf8");
    expect(source).toContain('component_key: Some("system.tenants".into())');
    expect(source).toContain('component_key: Some("system.menus".into())');

    const productSource = stripCfgFeatureItems(source, "platform-console");
    for (const removed of [
      "system.tenants",
      "system.menus",
      "system.products",
      "system.apps",
    ]) {
      expect(productSource).not.toContain(`Some("${removed}".into())`);
    }
    for (const kept of [
      "system.users",
      "system.roles",
      "system.depts",
      "system.dicts",
      "dashboard",
      "profile",
    ]) {
      expect(productSource).toContain(`Some("${kept}".into())`);
    }
  });
});
