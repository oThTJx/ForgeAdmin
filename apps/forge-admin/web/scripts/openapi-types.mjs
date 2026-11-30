#!/usr/bin/env node
// Generate TypeScript interfaces from an OpenAPI 3 document.
//
// Usage:
//   node scripts/openapi-types.mjs <openapi.json | http://host/openapi.json> [out.ts]
//
// With a running product: `npm run types:api` (see package.json).
// Zero dependencies — reads components.schemas and emits plain interfaces.
import { readFile, writeFile } from "node:fs/promises";

async function load(src) {
  if (/^https?:\/\//i.test(src)) {
    const res = await fetch(src);
    if (!res.ok) throw new Error(`fetch ${src} failed: ${res.status}`);
    return res.json();
  }
  return JSON.parse(await readFile(src, "utf8"));
}

function refName(ref) {
  return ref.split("/").pop();
}

function tsType(schema) {
  if (!schema) return "unknown";
  let base;
  if (schema.$ref) base = refName(schema.$ref);
  else if (Array.isArray(schema.enum))
    base = schema.enum.map((v) => JSON.stringify(v)).join(" | ");
  else if (schema.type === "array") base = `${tsType(schema.items)}[]`;
  else if (schema.type === "object" || schema.properties) {
    const props = schema.properties || {};
    const required = new Set(schema.required || []);
    const members = Object.entries(props).map(
      ([k, v]) => `${JSON.stringify(k)}${required.has(k) ? "" : "?"}: ${tsType(v)}`,
    );
    base = members.length ? `{ ${members.join("; ")} }` : "Record<string, unknown>";
  } else if (schema.type === "integer" || schema.type === "number") base = "number";
  else if (schema.type === "boolean") base = "boolean";
  else if (schema.type === "string") base = "string";
  else base = "unknown";
  return schema.nullable ? `${base} | null` : base;
}

function render(doc) {
  const schemas = doc.components?.schemas ?? {};
  const names = Object.keys(schemas).sort();
  const lines = [
    "// AUTO-GENERATED from OpenAPI. Do not edit by hand.",
    `// Source: ${doc.info?.title ?? "api"} ${doc.info?.version ?? ""}`.trim(),
    "",
  ];
  for (const name of names) {
    lines.push(`export interface ${name} ${tsType(schemas[name])}`);
  }
  if (names.length === 0) lines.push("export {};");
  return lines.join("\n") + "\n";
}

const src = process.argv[2];
if (!src) {
  console.error("usage: node scripts/openapi-types.mjs <openapi.json | url> [out.ts]");
  process.exit(2);
}
const doc = await load(src);
const out = render(doc);
if (process.argv[3]) {
  await writeFile(process.argv[3], out, "utf8");
  console.error(`wrote ${process.argv[3]} (${Object.keys(doc.components?.schemas ?? {}).length} interfaces)`);
} else {
  process.stdout.write(out);
}
