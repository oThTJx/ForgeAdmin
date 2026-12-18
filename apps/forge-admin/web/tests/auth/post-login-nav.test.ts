import { describe, expect, it } from "vitest";
import { postLoginPath, shouldSelectProduct } from "@/core/auth/post-login-nav";

describe("post-login-nav", () => {
  const products = [
    { id: "commerce.suite", title: "Commerce", home_path: "/biz/mall" },
    { id: "content.suite", title: "Content", home_path: "/dashboard" },
  ];

  it("does not force the picker for control or tenant_base", () => {
    expect(
      shouldSelectProduct({
        scope: "control",
        product_selection_required: false,
        products,
      }),
    ).toBe(false);
    expect(
      shouldSelectProduct({
        scope: "tenant_base",
        product_selection_required: false,
        product_id: null,
        products,
      }),
    ).toBe(false);
  });

  it("lands control on /console", () => {
    expect(postLoginPath({ scope: "control", product_selection_required: false })).toBe(
      "/console",
    );
  });

  it("lands tenant_base on /tenant", () => {
    expect(
      postLoginPath({
        scope: "tenant_base",
        product_selection_required: false,
        products,
      }),
    ).toBe("/tenant");
  });

  it("lands product on the bound product home_path, not products[0]", () => {
    expect(
      postLoginPath({
        scope: "product",
        product_selection_required: false,
        product_id: "content.suite",
        products,
      }),
    ).toBe("/dashboard");
  });

  it("routes to select-product when product selection is required", () => {
    expect(
      shouldSelectProduct({
        product_selection_required: true,
        products,
      }),
    ).toBe(true);
    expect(
      postLoginPath({
        product_selection_required: true,
        products,
      }),
    ).toBe("/select-product");
  });

  it("routes to change-password when must_change_password is set", () => {
    expect(
      postLoginPath({
        scope: "control",
        must_change_password: true,
      }),
    ).toBe("/change-password");
  });
});
