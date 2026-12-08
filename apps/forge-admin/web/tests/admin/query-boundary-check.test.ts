import { spawnSync } from "node:child_process";
import { mkdtempSync, mkdirSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { describe, expect, it } from "vitest";

const script = path.resolve("scripts/check-query-boundaries.mjs");

function fixture() {
  const root = mkdtempSync(path.join(tmpdir(), "forge-query-boundary-"));
  mkdirSync(path.join(root, "pages"), { recursive: true });
  writeFileSync(
    path.join(root, "pages", "good.tsx"),
    `
import { useQuery } from "@tanstack/react-query";
export function Good() {
  useQuery({ queryKey: ["good"], queryFn: () => client.get("/good") });
  return null;
}
`,
  );
  writeFileSync(
    path.join(root, "pages", "bad.tsx"),
    `
import { useEffect } from "react";
export function Bad() {
  useEffect(() => {
    void client.get("/bad");
  }, []);
  return null;
}
`,
  );
  writeFileSync(
    path.join(root, "pages", "exception.tsx"),
    `
import { useEffect } from "react";
export function Exception() {
  // query-boundary-exception: login bootstrap
  useEffect(() => {
    void client.get("/exception");
  }, []);
  return null;
}
`,
  );
  return root;
}

describe("query boundary checker", () => {
  it("accepts query reads and rejects read calls inside useEffect", () => {
    const root = fixture();
    const result = spawnSync(process.execPath, [script, root], {
      encoding: "utf8",
    });

    expect(result.status).toBe(1);
    expect(result.stderr).toContain("pages/bad.tsx");
    expect(result.stderr).not.toContain("pages/good.tsx");
    expect(result.stderr).not.toContain("pages/exception.tsx");
  });
});
