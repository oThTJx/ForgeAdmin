import { describe, expect, it } from "vitest";
import {
  deriveResources,
  type AdminSchemaArtifact,
  type ResourceOverrides,
} from "@/core/resources/derive";

const fixture: AdminSchemaArtifact = {
  schema_version: 1,
  resources: [
    {
      id: "orders",
      identity: { primary_key: "id" },
      permissions: {
        access: "orders.read",
        create: "orders.create",
        update: "orders.update",
        delete: "orders.delete",
      },
      fields: [
        {
          key: "status",
          kind: "text",
          list: "read_write",
          form: "read_write",
          detail: "read_write",
          filterable: true,
          validation: { enum_values: ["open", "closed"] },
        },
        {
          key: "secret_note",
          kind: "text",
          list: "hidden",
          form: "hidden",
          detail: "hidden",
        },
        {
          key: "paid",
          kind: "bool",
          list: "read_write",
          form: "read_write",
          detail: "read_write",
        },
      ],
    },
  ],
};

describe("deriveResources", () => {
  it("derives columns and editors from schema visibility and kinds", () => {
    const [orders] = deriveResources(fixture);
    expect(orders.titleKey).toBe("orders.title");
    expect(orders.columns).toHaveLength(2);
    expect(orders.columns.map((c) => c.key)).toEqual(["status", "paid"]);
    expect(orders.columns[0].labelKey).toBe("orders.status");
    expect(orders.columns[0].editor?.type).toBe("select");
    expect(orders.columns[1].editor?.type).toBe("switch");
    expect(orders.columns.every((c) => !c.hideInTable)).toBe(true);
  });

  it("keeps tenant scope out of tables, forms and filters", () => {
    const schema: AdminSchemaArtifact = {
      schema_version: 1,
      resources: [
        {
          id: "widgets",
          identity: { primary_key: "id" },
          permissions: {
            access: "widgets.read",
            create: "widgets.create",
            update: "widgets.update",
            delete: "widgets.delete",
          },
          fields: [
            {
              key: "tenant_id",
              kind: "text",
              list: "read_write",
              form: "read_write",
              detail: "read_write",
              filterable: true,
            },
            {
              key: "name",
              kind: "text",
              list: "read_write",
              form: "read_write",
              detail: "read_write",
            },
          ],
        },
      ],
    };
    const [widgets] = deriveResources(schema);
    const tenant = widgets.columns.find((column) => column.key === "tenant_id");
    expect(tenant?.hideInTable).toBe(true);
    expect(tenant?.hideInForm).toBe(true);
    expect(tenant?.filterable).toBe(false);
  });

  it("lets overrides win over derivation", () => {    const overrides: ResourceOverrides = {
      orders: {
        routes: { listPath: "/admin/biz-orders" },
        fields: {
          paid: { editor: { type: "select", options: [{ value: 1, label: "Y" }] } },
        },
        cells: {
          status: () => "custom",
        },
      },
    };
    const [orders] = deriveResources(fixture, overrides);
    expect(orders.listPath).toBe("/admin/biz-orders");
    expect(orders.columns.find((c) => c.key === "paid")?.editor?.type).toBe("select");
    expect(orders.cells.status?.(null, {})).toBe("custom");
  });

  it("accounts one ResourceMeta per schema resource", () => {
    const derived = deriveResources(fixture);
    expect(derived).toHaveLength(fixture.resources.length);
  });
});
