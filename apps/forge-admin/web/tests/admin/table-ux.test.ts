import { describe, expect, it } from "vitest";
import { defaultProTableOptions, mapCrudWriteError } from "@/core/platform/table-ux";

describe("table-ux", () => {
  it("defaults density and fullscreen on", () => {
    expect(defaultProTableOptions()).toEqual({
      density: true,
      fullScreen: true,
      reload: true,
      setting: false,
    });
    expect(defaultProTableOptions({ setting: true }).setting).toBe(true);
  });

  it("maps optimistic lock conflict separately from username taken", () => {
    const t = (key: string) => key;
    const lock = mapCrudWriteError(
      Object.assign(new Error("version mismatch"), { code: "conflict" }),
      { resourceKey: "system.users", t },
    );
    expect(lock.isOptimisticLock).toBe(true);
    expect(lock.message).toBe("errors.conflict");

    const taken = mapCrudWriteError(new Error("username already exists"), {
      resourceKey: "system.users",
      t,
    });
    expect(taken.isUsernameTaken).toBe(true);
    expect(taken.message).toBe("users.usernameExists");
  });
});
