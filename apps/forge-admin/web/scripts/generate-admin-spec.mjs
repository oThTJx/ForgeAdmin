#!/usr/bin/env node
/**
 * Emit src/spec/generated.ts from the committed Admin Stable v1 schema artifact.
 */
import { createHash } from "node:crypto";
import { readdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, relative } from "node:path";
import { fileURLToPath } from "node:url";
import { normalizeArtifactBytes } from "./artifact-bytes.mjs";
import { deriveActiveKeys } from "./sku-active-keys.mjs";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const schemaPath = join(root, "src", "spec", "admin-schema.json");
const outPath = join(root, "src", "spec", "generated.ts");

const raw = readFileSync(schemaPath);
const sha256 = createHash("sha256")
  .update(normalizeArtifactBytes(raw))
  .digest("hex");
const doc = JSON.parse(raw.toString("utf8"));

if (typeof doc.schema_version !== "number") {
  throw new Error("admin-schema.json missing schema_version");
}
if (!Array.isArray(doc.resources)) {
  throw new Error("admin-schema.json missing resources[]");
}

const ids = doc.resources.map((r) => r.id);
const dup = ids.find((id, i) => ids.indexOf(id) !== i);
if (dup) {
  throw new Error(`duplicate resource id: ${dup}`);
}

const fieldKindToTs = {
  text: "string",
  int: "number",
  float: "number",
  bool: "boolean",
  timestamp: "string",
  date: "string",
  json: "unknown",
  uuid: "string",
  decimal: "string",
  enum: "string",
};

function lit(value) {
  return JSON.stringify(value);
}

function ident(key) {
  return /^[A-Za-z_][A-Za-z0-9_]*$/.test(key) ? key : lit(key);
}

function collectComponentKeys(resource) {
  const views = resource.views ?? {};
  const keys = [];
  for (const view of Object.values(views)) {
    if (view && typeof view.component_key === "string" && view.component_key) {
      keys.push(view.component_key);
    }
  }
  return [...new Set(keys)].sort();
}

const resourceBlocks = [];
const typeMapEntries = [];
const resourcesObjectEntries = [];

for (const resource of doc.resources) {
  const id = resource.id;
  const fields = resource.fields ?? [];
  const actions = (resource.actions ?? []).map((a) => a.name).sort();
  const fieldKeys = fields.map((f) => f.key).sort();
  const componentKeys = collectComponentKeys(resource);

  const fieldTypeLines = fields
    .map((f) => {
      const ts = fieldKindToTs[f.kind] ?? "unknown";
      const optional = f.nullable ? "?" : "";
      return `    ${ident(f.key)}${optional}: ${ts};`;
    })
    .join("\n");

  const inputLines = fields
    .filter((f) => f.form === "read_write")
    .map((f) => {
      const ts = fieldKindToTs[f.kind] ?? "unknown";
      const optional = f.nullable ? "?" : "";
      return `    ${ident(f.key)}${optional}: ${ts};`;
    })
    .join("\n");

  const idTypeName = id
    .split(/[^A-Za-z0-9]+/)
    .filter(Boolean)
    .map((p) => p[0].toUpperCase() + p.slice(1))
    .join("");

  resourceBlocks.push(`export type ${idTypeName}Row = {
${fieldTypeLines || "    // no fields"}
};

export type ${idTypeName}Input = {
${inputLines || "    // no writable fields"}
};
`);

  const fieldKeyUnion =
    fieldKeys.length === 0 ? "never" : fieldKeys.map(lit).join(" | ");
  const actionUnion =
    actions.length === 0 ? "never" : actions.map(lit).join(" | ");
  const componentUnion =
    componentKeys.length === 0 ? "never" : componentKeys.map(lit).join(" | ");

  typeMapEntries.push(`  ${lit(id)}: {
    id: ${lit(id)};
    row: ${idTypeName}Row;
    input: ${idTypeName}Input;
    fields: ${fieldKeyUnion};
    actions: ${actionUnion};
    componentKeys: ${componentUnion};
  };`);

  resourcesObjectEntries.push(`  ${lit(id)}: ${lit({
    id,
    accessPermission: resource.permissions?.access ?? null,
    ownerId: resource.owner_id ?? "",
    fields: fieldKeys,
    actions,
    componentKeys,
  })} as const`);
}

const resourceIdUnion = ids.map(lit).join(" | ");

const header = `/* eslint-disable */
/**
 * GENERATED FILE — do not edit by hand.
 * Source: apps/forge-admin/web/src/spec/admin-schema.json
 * SHA-256: ${sha256}
 */
`;

const body = `${header}
export const ADMIN_SCHEMA_VERSION = ${lit(doc.schema_version)} as const;
export const ADMIN_SCHEMA_CHECKSUM = ${lit(doc.checksum)} as const;
export const ADMIN_SCHEMA_SHA256 = ${lit(sha256)} as const;

export const RESOURCE_IDS = [
${ids.map((id) => `  ${lit(id)},`).join("\n")}
] as const;

export type ResourceId = ${resourceIdUnion};

${resourceBlocks.join("\n")}
export type ResourceTypeMap = {
${typeMapEntries.join("\n")}
};

export const RESOURCES = {
${resourcesObjectEntries.join(",\n")}
} as const satisfies {
  [K in ResourceId]: {
    id: K;
    accessPermission: string | null;
    ownerId: string;
    fields: readonly string[];
    actions: readonly string[];
    componentKeys: readonly string[];
  };
};
`;

writeFileSync(outPath, body);
console.log(
  `generated ${outPath} (${ids.length} resources, sha256=${sha256.slice(0, 12)}…)`,
);

// --- registry.tsx from active schema (Task 9) ---

// Active keys are derived from the schema exported by the binary built for
// this SKU (see sku-active-keys.mjs): schema resources/slots plus shell keys
// gated by the artifact's compiled_modules / compiled_features signal.
// bundled-pages.ts statically imports only those pages' meta modules so
// inactive pages never enter the dependency graph.
const activeKeyList = deriveActiveKeys(doc);

const activeKeysPath = join(root, "src", "spec", "active-keys.ts");
const activeKeysBody = `/**
 * GENERATED FILE — do not edit by hand.
 * Source: apps/forge-admin/web/src/spec/admin-schema.json
 * SHA-256: ${sha256}
 *
 * Component keys this SKU binary activates. bundled-pages.ts imports only
 * these pages' meta modules; inactive pages stay out of the dependency graph.
 */
export const ACTIVE_COMPONENT_KEYS: readonly string[] = [
${activeKeyList.map((key) => `  ${JSON.stringify(key)},`).join("\n")}
];
`;
writeFileSync(activeKeysPath, activeKeysBody);
console.log(`generated ${activeKeysPath} (${activeKeyList.length} active keys)`);

function* walkMeta(dir) {
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    const full = join(dir, entry.name);
    if (entry.isDirectory()) yield* walkMeta(full);
    else if (entry.name === "meta.ts") yield full;
  }
}

const modulesDir = join(root, "src", "modules");
const keyByFile = new Map();
const missingKey = [];
for (const file of walkMeta(modulesDir)) {
  const key = readFileSync(file, "utf8").match(/key:\s*"([^"]+)"/)?.[1];
  if (!key) {
    missingKey.push(file);
    continue;
  }
  keyByFile.set(key, relative(join(root, "src"), file).replace(/\\/g, "/").replace(/\.ts$/, ""));
}
// fail-fast：任一 meta.ts 缺字面量 key 即构建失败（防页面静默掉出清单）。
if (missingKey.length) {
  throw new Error(`meta.ts missing literal key: ${missingKey.join(", ")}`);
}

const imports = [];
const entries = [];
let i = 0;
for (const key of activeKeyList) {
  const rel = keyByFile.get(key);
  if (!rel) continue;
  const name = `meta${i++}`;
  imports.push(`import ${name} from "../${rel}";`);
  entries.push(`  ${JSON.stringify(key)}: ${name},`);
}
const bundledPagesBody = `/**
 * GENERATED FILE — do not edit by hand.
 * Source: admin-schema.json + modules/**\\/meta.ts.
 * Only active page metas are imported; inactive pages never enter the
 * dependency graph, so their lazy page chunks are not bundled.
 */
import type { PageMeta } from "@/core/page-meta";
${imports.join("\n")}

export const BUNDLED_PAGES: Record<string, PageMeta> = {
${entries.join("\n")}
};
`;
const bundledPagesPath = join(root, "src", "runtime", "bundled-pages.ts");
writeFileSync(bundledPagesPath, bundledPagesBody);
console.log(`generated ${bundledPagesPath} (${entries.length} pages)`);
