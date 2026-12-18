import fs from "node:fs";
import path from "node:path";
import { describe, expect, it } from "vitest";

const MODULES_ROOT = path.resolve(__dirname, "../../src/modules");

/** Product shells that already wrap AdminPage + AdminState. */
const ALLOWED_SHELLS =
  /AdminPage|AdminState|CrudModalPage|CrudDrawerPage|IntegrationsKindPage|BusinessMessagingPage/;

function walkPages(dir: string, out: string[] = []): string[] {
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const target = path.join(dir, entry.name);
    if (entry.isDirectory()) walkPages(target, out);
    else if (entry.name === "page.tsx") out.push(target);
  }
  return out;
}

function pageHasShell(file: string, seen = new Set<string>()): boolean {
  if (seen.has(file)) return false;
  seen.add(file);
  const text = fs.readFileSync(file, "utf8");
  if (ALLOWED_SHELLS.test(text)) return true;
  // One-hop re-exports (channels/mail/sms → IntegrationsPage).
  const reexport = text.match(
    /export\s*\{[^}]+\}\s*from\s*["']([^"']+)["']/,
  );
  if (!reexport) return false;
  const target = path.resolve(path.dirname(file), `${reexport[1]}.tsx`);
  const alt = path.resolve(path.dirname(file), reexport[1]);
  const resolved = fs.existsSync(target)
    ? target
    : fs.existsSync(`${alt}.ts`)
      ? `${alt}.ts`
      : fs.existsSync(alt)
        ? alt
        : null;
  return resolved ? pageHasShell(resolved, seen) : false;
}

describe("AdminState coverage", () => {
  it("every module page uses AdminPage/AdminState or a CRUD shell", () => {
    const pages = walkPages(MODULES_ROOT);
    expect(pages.length).toBeGreaterThan(10);

    const offenders = pages.filter((file) => !pageHasShell(file));

    expect(
      offenders.map((file) => path.relative(MODULES_ROOT, file).replace(/\\/g, "/")),
    ).toEqual([]);
  });
});
