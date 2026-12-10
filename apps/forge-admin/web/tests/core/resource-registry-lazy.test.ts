import { beforeEach, describe, expect, it, vi } from "vitest";

const deriveSpy = vi.hoisted(() =>
  vi.fn((..._args: unknown[]) => [
    {
      id: "users",
      titleKey: "users.title",
      listPath: "/admin/users",
      writePath: "/admin/users",
      idField: "id",
      searchable: true,
      create: true,
      update: true,
      delete: true,
      columns: [],
      relations: [],
    },
  ]),
);

vi.mock("@/core/resources/derive", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/core/resources/derive")>();
  return {
    ...actual,
    deriveResources: deriveSpy,
  };
});

vi.mock("@/spec/admin-schema.json", () => ({
  default: { version: 1, checksum: "test", resources: [] },
}));

describe("getCrudResources laziness", () => {
  beforeEach(() => {
    deriveSpy.mockClear();
    vi.resetModules();
  });

  it("does not derive on import; memoizes after the first get", async () => {
    await import("@/core/resources/resource-registry");
    expect(deriveSpy).not.toHaveBeenCalled();

    const { getCrudResources } = await import(
      "@/core/resources/resource-registry"
    );
    const first = getCrudResources();
    expect(deriveSpy).toHaveBeenCalledTimes(1);
    const second = getCrudResources();
    expect(deriveSpy).toHaveBeenCalledTimes(1);
    expect(second).toBe(first);
    expect(first.users?.schemaId).toBe("users");
  });
});
