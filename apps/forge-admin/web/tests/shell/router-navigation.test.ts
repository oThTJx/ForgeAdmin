import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { describe, expect, it } from "vitest";

const WEB_SRC = resolve(import.meta.dirname, "../../src");

describe("router navigation", () => {
  it("uses React Router data transitions for page navigation", () => {
    const source = readFileSync(resolve(WEB_SRC, "app/App.tsx"), "utf8");

    expect(source).toContain("createBrowserRouter");
    expect(source).toContain("RouterProvider");
    expect(source).not.toContain("useTransitions={false}");
  });
});
