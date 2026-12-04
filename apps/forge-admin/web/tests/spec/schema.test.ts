import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";
import { normalizeArtifactBytes } from "../../scripts/artifact-bytes.mjs";
import {
  ADMIN_SCHEMA_CHECKSUM,
  ADMIN_SCHEMA_SHA256,
  ADMIN_SCHEMA_VERSION,
  RESOURCE_IDS,
  RESOURCES,
  assertChecksumMatchesArtifact,
  decodeAdminSchema,
  type ResourceId,
  type ResourceTypeMap,
} from "@/spec";

const schemaPath = join(
  dirname(fileURLToPath(import.meta.url)),
  "../../src/spec/admin-schema.json",
);

describe("admin spec", () => {
  it("checksum matches the source JSON artifact field and SHA-256", () => {
    const raw = readFileSync(schemaPath);
    const doc = JSON.parse(raw.toString("utf8")) as {
      checksum: string;
      schema_version: number;
    };
    expect(doc.schema_version).toBe(ADMIN_SCHEMA_VERSION);
    expect(doc.checksum).toBe(ADMIN_SCHEMA_CHECKSUM);
    expect(createHash("sha256").update(normalizeArtifactBytes(raw)).digest("hex")).toBe(
      ADMIN_SCHEMA_SHA256,
    );
  });

  it("hashes LF and CRLF artifacts identically", () => {
    const raw = readFileSync(schemaPath, "utf8");
    const crlf = Buffer.from(raw.replace(/\r\n/g, "\n").replace(/\n/g, "\r\n"));
    expect(
      createHash("sha256").update(normalizeArtifactBytes(crlf)).digest("hex"),
    ).toBe(ADMIN_SCHEMA_SHA256);
  });

  it("generated resource constants expose typed IDs, fields, actions, and component keys", () => {
    expect(RESOURCE_IDS.length).toBeGreaterThan(0);
    expect(RESOURCE_IDS).toContain("orders");
    expect(RESOURCES.orders.id).toBe("orders");
    expect(RESOURCES.orders.fields).toContain("title");
    expect(RESOURCES.orders.actions).toContain("create");
    expect(Array.isArray(RESOURCES.orders.componentKeys)).toBe(true);

    const ordersId: ResourceId = "orders";
    type OrdersFields = ResourceTypeMap["orders"]["fields"];
    const title: OrdersFields = "title";
    expect(title).toBe("title");
    expect(ordersId).toBe("orders");
  });

  it("decodeAdminSchema accepts the committed artifact", () => {
    const doc = decodeAdminSchema(
      JSON.parse(readFileSync(schemaPath, "utf8")),
    );
    expect(doc.resources.length).toBe(RESOURCE_IDS.length);
    assertChecksumMatchesArtifact(doc);
  });

  it("duplicate resource IDs fail validation", () => {
    expect(() =>
      decodeAdminSchema({
        schema_version: ADMIN_SCHEMA_VERSION,
        checksum: "x",
        resources: [{ id: "orders" }, { id: "orders" }],
      }),
    ).toThrow(/duplicate resource id/);
  });

  it("unknown schema major version fails", () => {
    expect(() =>
      decodeAdminSchema({
        schema_version: ADMIN_SCHEMA_VERSION + 1,
        checksum: "x",
        resources: [],
      }),
    ).toThrow(/unsupported schema_version/);
  });
});
