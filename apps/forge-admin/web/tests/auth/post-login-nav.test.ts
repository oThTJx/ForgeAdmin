import { describe, expect, it } from "vitest";
import { postLoginPath, shouldSelectProduct } from "@/core/auth/post-login-nav";

describe("post-login-nav", () => {
  const products = [
    { id: "commerce.suite", title: "Commerce", home_path: "/biz/mall" },
    { id: "platform.console", title: "Platform", home_path: "/dashboard" },
  ];
  it("does not force the picker when a product is already bound", () => {
    expect(
      shouldSelectProduct({
        product_selection_required: false,
        product_id: "platform.console",
        products,
      }),
    ).toBe(false);
  });

  it("lands on the bound product home_path, not products[0]", () => {
    expect(
      postLoginPath({
        product_selection_required: false,
        product_id: "platform.console",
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
  });
});
