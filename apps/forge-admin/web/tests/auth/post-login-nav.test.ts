import { describe, expect, it } from "vitest";
import { postLoginPath, shouldSelectApp } from "@/core/auth/post-login-nav";

describe("post-login-nav", () => {
  const manyApps = [
    { app_key: "forge.app.mall", home_path: "/biz/mall" },
    { app_key: "forge.app.platform", home_path: "/dashboard" },
  ];

  it("does not force picker when selection is not required even with many apps", () => {
    expect(
      shouldSelectApp({
        app_selection_required: false,
        app_key: "forge.app.platform",
        applications: manyApps,
      }),
    ).toBe(false);
  });

  it("lands on the bound app home_path, not applications[0]", () => {
    expect(
      postLoginPath({
        app_selection_required: false,
        app_key: "forge.app.platform",
        applications: manyApps,
      }),
    ).toBe("/dashboard");
  });

  it("routes to select-app when selection is required", () => {
    expect(
      shouldSelectApp({
        app_selection_required: true,
        applications: manyApps,
      }),
    ).toBe(true);
  });
});
