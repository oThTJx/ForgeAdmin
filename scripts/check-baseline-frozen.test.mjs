// Contract test for the published-migration freeze gate (W8-4).
import { execFileSync } from "node:child_process";
import { mkdirSync, mkdtempSync, writeFileSync, readFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import test from "node:test";
import assert from "node:assert/strict";

const ROOT = join(dirname(fileURLToPath(import.meta.url)), "..");
const SCRIPT = join(ROOT, "scripts", "check-baseline-frozen.mjs");

function run(args, options = {}) {
  try {
    const stdout = execFileSync(process.execPath, [SCRIPT, ...args], {
      encoding: "utf8",
      ...options,
    });
    return { status: 0, output: stdout };
  } catch (error) {
    return {
      status: error.status ?? 1,
      output: `${error.stdout ?? ""}${error.stderr ?? ""}`,
    };
  }
}

function fixtureRoot() {
  const root = mkdtempSync(join(tmpdir(), "baseline-frozen-"));
  const dir = join(root, "crates", "modules", "demo", "src", "migrations");
  mkdirSync(dir, { recursive: true });
  writeFileSync(join(dir, "0001_baseline.sql"), "CREATE TABLE demo (id text);\n");
  writeFileSync(join(dir, "0009_demo.sql"), "ALTER TABLE demo ADD COLUMN name text;\n");
  return root;
}

test("baseline-frozen passes on the repository's locked migrations", () => {
  const result = run(["--root", ROOT]);
  assert.equal(result.status, 0, result.output);
  assert.match(result.output, /BASELINE-FROZEN OK/);
});

test("baseline-frozen fails when a published migration changes", () => {
  const root = fixtureRoot();
  assert.equal(run(["--root", root, "--update"]).status, 0);
  writeFileSync(
    join(root, "crates", "modules", "demo", "src", "migrations", "0001_baseline.sql"),
    "CREATE TABLE demo (id text, tampered text);\n",
  );
  const result = run(["--root", root]);
  assert.equal(result.status, 1, result.output);
  assert.match(result.output, /0001_baseline\.sql: published migration changed/);
});

test("baseline-frozen reports a new baseline without failing", () => {
  const root = fixtureRoot();
  assert.equal(run(["--root", root, "--update"]).status, 0);
  const other = join(root, "crates", "modules", "other", "src", "migrations");
  mkdirSync(other, { recursive: true });
  writeFileSync(join(other, "0001_baseline.sql"), "CREATE TABLE other (id text);\n");
  const result = run(["--root", root]);
  assert.equal(result.status, 0, result.output);
  assert.match(result.output, /other\/src\/migrations\/0001_baseline\.sql/);
  const lock = JSON.parse(
    readFileSync(join(root, "scripts", "migrations.lock.json"), "utf8"),
  );
  assert.ok(lock.baselines["crates/modules/demo/src/migrations/0001_baseline.sql"]);
});
