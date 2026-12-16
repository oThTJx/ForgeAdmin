#!/usr/bin/env node
/**
 * L1–L6 module layout gate.
 * Spec: docs/superpowers/specs/2026-12-16-module-kind-directory-layout-design.md
 *
 *   node scripts/check-module-layout.mjs --self-test
 *   node scripts/check-module-layout.mjs
 */
import { execFileSync } from "node:child_process";
import {
  existsSync,
  mkdirSync,
  readFileSync,
  readdirSync,
  statSync,
  writeFileSync,
} from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const __dirname = dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = resolve(__dirname, "..");
const FIXTURE_ROOT = join(__dirname, "check-module-layout.fixtures");
const ALLOWED_KINDS = new Set(["platform", "app", "hosted", "internal"]);
const BANNED_PREFIX = /^forge-(app|hosted|platform|plugin|extension)-/;

function readJson(path) {
  return JSON.parse(readFileSync(path, "utf8"));
}

function packageName(tomlPath) {
  const raw = readFileSync(tomlPath, "utf8");
  const m = raw.match(/^\s*name\s*=\s*"([^"]+)"/m);
  return m ? m[1] : null;
}

/**
 * @param {{
 *   modulesRoot: string,
 *   catalog: Array<{id: string, module_kind: string}>,
 *   tomlCrates: Record<string, {crate: string, api: string}>,
 *   members: string[],
 * }} opts
 * @returns {string[]}
 */
export function checkLayout({ modulesRoot, catalog, tomlCrates, members }) {
  const violations = [];
  const memberSet = new Set(members.map((m) => m.replaceAll("\\", "/")));

  if (!existsSync(modulesRoot)) {
    violations.push("L1: missing crates/modules directory");
    return violations;
  }

  for (const name of readdirSync(modulesRoot)) {
    const full = join(modulesRoot, name);
    const st = statSync(full);
    if (st.isDirectory()) {
      if (!ALLOWED_KINDS.has(name)) {
        violations.push(`L1: unexpected directory crates/modules/${name}`);
      }
    } else if (name !== "README.md") {
      violations.push(`L1: unexpected file crates/modules/${name}`);
    }
  }

  /** @type {Map<string, {kind: string, dir: string}>} */
  const diskByName = new Map();
  const apiFields = new Set();
  for (const row of Object.values(tomlCrates)) {
    if (row.api) apiFields.add(row.api);
  }
  // L6 inventory = catalog ∩ modules.toml (crate names present in both).
  const catalogIds = new Set(
    catalog.map((row) => row?.id).filter((id) => typeof id === "string"),
  );
  const knownImpls = new Set();
  for (const [id, row] of Object.entries(tomlCrates)) {
    if (!catalogIds.has(id)) continue;
    if (row.crate) knownImpls.add(row.crate);
  }

  for (const kind of ALLOWED_KINDS) {
    const kindPath = join(modulesRoot, kind);
    if (!existsSync(kindPath)) continue;
    for (const name of readdirSync(kindPath)) {
      const dir = join(kindPath, name);
      if (!statSync(dir).isDirectory()) continue;

      if (!name.startsWith("forge-module-")) {
        violations.push(
          `L4: crate dir must start with forge-module-: crates/modules/${kind}/${name}`,
        );
      }
      if (BANNED_PREFIX.test(name)) {
        violations.push(
          `L5: banned kind-encoded prefix: crates/modules/${kind}/${name}`,
        );
      }

      const tomlPath = join(dir, "Cargo.toml");
      if (!existsSync(tomlPath)) {
        violations.push(
          `L4: missing Cargo.toml in crates/modules/${kind}/${name}`,
        );
        continue;
      }
      const pkg = packageName(tomlPath);
      if (!pkg) {
        violations.push(
          `L4: missing [package].name in crates/modules/${kind}/${name}/Cargo.toml`,
        );
      } else {
        if (pkg !== name) {
          violations.push(`L4: package.name=${pkg} != dir ${name}`);
        }
        if (BANNED_PREFIX.test(pkg)) {
          violations.push(`L5: banned package name: ${pkg}`);
        }
      }
      diskByName.set(name, { kind, dir });
    }
  }

  for (const row of catalog) {
    const id = row.id;
    const kind = row.module_kind;
    const entry = tomlCrates[id];
    if (!entry) {
      violations.push(`L2: catalog id ${id} missing from modules.toml mapping`);
      continue;
    }
    if (!ALLOWED_KINDS.has(kind)) {
      violations.push(`L2: unknown module_kind=${kind} for ${id}`);
      continue;
    }
    const crate = entry.crate;
    const expected = `crates/modules/${kind}/${crate}`;
    if (!memberSet.has(expected)) {
      violations.push(
        `L2: ${crate} expected workspace member ${expected}`,
      );
    }
    const onDisk = diskByName.get(crate);
    if (!onDisk || onDisk.kind !== kind) {
      violations.push(
        `L2: ${crate} expected on disk at ${expected}/, got ${
          onDisk ? `crates/modules/${onDisk.kind}/${crate}` : "missing"
        }`,
      );
    }
  }

  for (const [name, { kind }] of diskByName) {
    if (!name.endsWith("-api")) continue;
    if (!/^forge-module-.+-api$/.test(name)) continue;
    const impl = name.replace(/-api$/, "");
    const implEntry = diskByName.get(impl);
    if (!implEntry || implEntry.kind !== kind) {
      violations.push(
        `L3: ${name} missing impl ${impl} under crates/modules/${kind}/`,
      );
    }
  }

  for (const [name, { kind }] of diskByName) {
    if (name.endsWith("-api")) {
      if (!apiFields.has(name)) {
        violations.push(
          `L6: api crate crates/modules/${kind}/${name} not listed in any modules.toml api field`,
        );
      }
      continue;
    }
    if (!knownImpls.has(name)) {
      violations.push(
        `L6: impl crates/modules/${kind}/${name} not in catalog∩modules.toml inventory`,
      );
    }
  }

  return violations;
}

function runFixture(name, { expectPass, expectCode }) {
  const dir = join(FIXTURE_ROOT, name);
  const catalog = readJson(join(dir, "catalog.json"));
  const tomlCrates = readJson(join(dir, "modules-toml-crates.json"));
  const members = readJson(join(dir, "members.json"));
  const modulesRoot = join(dir, "crates/modules");
  const violations = checkLayout({
    modulesRoot,
    catalog,
    tomlCrates,
    members,
  });
  const failed = violations.length > 0;
  if (expectPass && failed) {
    throw new Error(
      `fixture ${name} expected PASS, got:\n${violations.join("\n")}`,
    );
  }
  if (!expectPass) {
    if (!failed) throw new Error(`fixture ${name} expected FAIL, got PASS`);
    if (
      expectCode &&
      !violations.some((v) => v.startsWith(`${expectCode}:`))
    ) {
      throw new Error(
        `fixture ${name} expected code ${expectCode}, got:\n${violations.join("\n")}`,
      );
    }
  }
  console.log(`OK fixture ${name}`);
}

function selfTest() {
  runFixture("valid", { expectPass: true });
  runFixture("flat-root", { expectPass: false, expectCode: "L1" });
  runFixture("kind-mismatch", { expectPass: false, expectCode: "L2" });
  runFixture("orphan-api", { expectPass: false, expectCode: "L3" });
  runFixture("bad-prefix", { expectPass: false, expectCode: "L5" });
  runFixture("unknown-crate", { expectPass: false, expectCode: "L6" });
  console.log("check-module-layout SelfTest OK");
}

function parseWorkspaceMembers(raw) {
  const m = raw.match(/members\s*=\s*\[([\s\S]*?)\]/);
  if (!m) return [];
  return [...m[1].matchAll(/"([^"]+)"/g)].map((x) => x[1]);
}

function parseModulesToml(raw) {
  /** @type {Record<string, {crate: string, api: string}>} */
  const rows = {};
  for (const block of raw.split(/^\[\[module\]\]/m).slice(1)) {
    const id = block.match(/^\s*id\s*=\s*"([^"]+)"/m)?.[1];
    const crate = block.match(/^\s*crate\s*=\s*"([^"]+)"/m)?.[1];
    const api = block.match(/^\s*api\s*=\s*"([^"]*)"/m)?.[1] ?? "";
    if (id && crate) rows[id] = { crate, api };
  }
  return rows;
}

function exportCatalog() {
  if (!process.env.CARGO_BUILD_JOBS) {
    process.env.CARGO_BUILD_JOBS = "1";
  }
  const raw = execFileSync(
    "cargo",
    [
      "run",
      "-q",
      "-p",
      "forge-admin-server",
      "--bin",
      "export-module-catalog",
      "--all-features",
    ],
    {
      cwd: REPO_ROOT,
      encoding: "utf8",
      stdio: ["ignore", "pipe", "pipe"],
    },
  );
  return JSON.parse(raw);
}

function liveCheck() {
  const modulesRoot = join(REPO_ROOT, "crates/modules");
  const tomlCrates = parseModulesToml(
    readFileSync(join(REPO_ROOT, "modules.toml"), "utf8"),
  );
  const members = parseWorkspaceMembers(
    readFileSync(join(REPO_ROOT, "Cargo.toml"), "utf8"),
  ).filter((m) => m.includes("crates/modules/"));
  let catalog;
  try {
    catalog = exportCatalog();
  } catch (e) {
    console.error(`FAIL: export-module-catalog failed: ${e.message || e}`);
    if (e.stderr) console.error(String(e.stderr).slice(-2000));
    process.exit(1);
  }
  const violations = checkLayout({
    modulesRoot,
    catalog,
    tomlCrates,
    members,
  });
  if (violations.length) {
    console.error("MODULE LAYOUT violations:");
    for (const v of violations) console.error(`  ${v}`);
    process.exit(1);
  }
  console.log("check-module-layout OK");
}

/** Ensure fixture trees exist (idempotent writer for --self-test bootstrap). */
function ensureFixtures() {
  if (existsSync(join(FIXTURE_ROOT, "valid", "catalog.json"))) return;

  const pkg = (name) =>
    `[package]\nname = "${name}"\nversion = "0.0.0"\nedition = "2021"\n`;

  function writeTree(fixture, dirs, catalog, toml, members) {
    const root = join(FIXTURE_ROOT, fixture);
    mkdirSync(join(root, "crates/modules"), { recursive: true });
    writeFileSync(join(root, "crates/modules/README.md"), "# modules\n");
    for (const d of dirs) {
      const abs = join(root, d);
      mkdirSync(abs, { recursive: true });
      writeFileSync(join(abs, "Cargo.toml"), pkg(d.split("/").pop()));
    }
    writeFileSync(join(root, "catalog.json"), `${JSON.stringify(catalog, null, 2)}\n`);
    writeFileSync(
      join(root, "modules-toml-crates.json"),
      `${JSON.stringify(toml, null, 2)}\n`,
    );
    writeFileSync(
      join(root, "members.json"),
      `${JSON.stringify(members, null, 2)}\n`,
    );
  }

  const catalogValid = [
    { id: "forge.module.system", module_kind: "platform", hosts: [] },
    { id: "forge.module.mall", module_kind: "app", hosts: [] },
    {
      id: "forge.module.distribution",
      module_kind: "hosted",
      hosts: ["forge.module.mall"],
    },
    { id: "forge.module.health", module_kind: "internal", hosts: [] },
  ];
  const tomlValid = {
    "forge.module.system": { crate: "forge-module-system", api: "" },
    "forge.module.mall": { crate: "forge-module-mall", api: "" },
    "forge.module.distribution": {
      crate: "forge-module-distribution",
      api: "forge-module-distribution-api",
    },
    "forge.module.health": { crate: "forge-module-health", api: "" },
  };
  const membersValid = [
    "crates/modules/platform/forge-module-system",
    "crates/modules/app/forge-module-mall",
    "crates/modules/hosted/forge-module-distribution",
    "crates/modules/hosted/forge-module-distribution-api",
    "crates/modules/internal/forge-module-health",
  ];
  const dirsValid = [
    "crates/modules/platform/forge-module-system",
    "crates/modules/app/forge-module-mall",
    "crates/modules/hosted/forge-module-distribution",
    "crates/modules/hosted/forge-module-distribution-api",
    "crates/modules/internal/forge-module-health",
  ];

  writeTree("valid", dirsValid, catalogValid, tomlValid, membersValid);
  writeTree(
    "flat-root",
    [...dirsValid, "crates/modules/forge-module-extra"],
    catalogValid,
    tomlValid,
    membersValid,
  );
  writeTree(
    "kind-mismatch",
    [
      "crates/modules/app/forge-module-system",
      "crates/modules/app/forge-module-mall",
      "crates/modules/hosted/forge-module-distribution",
      "crates/modules/hosted/forge-module-distribution-api",
      "crates/modules/internal/forge-module-health",
    ],
    catalogValid,
    tomlValid,
    [
      "crates/modules/app/forge-module-system",
      "crates/modules/app/forge-module-mall",
      "crates/modules/hosted/forge-module-distribution",
      "crates/modules/hosted/forge-module-distribution-api",
      "crates/modules/internal/forge-module-health",
    ],
  );
  writeTree(
    "orphan-api",
    ["crates/modules/hosted/forge-module-distribution-api"],
    [
      {
        id: "forge.module.distribution",
        module_kind: "hosted",
        hosts: ["forge.module.mall"],
      },
    ],
    {
      "forge.module.distribution": {
        crate: "forge-module-distribution",
        api: "forge-module-distribution-api",
      },
    },
    ["crates/modules/hosted/forge-module-distribution-api"],
  );
  writeTree("bad-prefix", ["crates/modules/app/forge-app-mall"], [], {}, []);
  writeTree(
    "unknown-crate",
    [...dirsValid, "crates/modules/platform/forge-module-foo"],
    catalogValid,
    tomlValid,
    membersValid,
  );
}

const args = process.argv.slice(2);
if (args.includes("--self-test")) {
  ensureFixtures();
  selfTest();
} else if (args.includes("--write-fixtures")) {
  ensureFixtures();
  console.log("fixtures written");
} else {
  liveCheck();
}
