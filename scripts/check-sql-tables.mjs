#!/usr/bin/env node
/**
 * SQL table reference gate: Rust code must not name a table that no shipped
 * migration creates.
 *
 * This is the defect class `migrations_gate.rs` cannot see: that gate compares
 * the shipped baseline against the same fragment chain, so a table that no
 * fragment creates is invisible in both halves while `pg_catalog/*.rs` happily
 * queries it (the 2026-12 `forge_tenant_entitlements` / `forge_usage_*` /
 * `forge_scim_users` / `forge_read_model_tenant` incident).
 *
 * Migration authority (what counts as "created"):
 *   - every `**\/migrations/**\/*.sql` below `crates/` and `apps/` (Module
 *     baselines and later fragments + the host baseline). The host RLS owner
 *     `apps/forge-admin/server/src/database/rls/` is excluded: it builds DDL
 *     with `format()` and creates no table;
 *   - SQL pulled in through `include_str!("...sql")`;
 *   - SQL that a compiled migration carries as a Rust constant: a
 *     migration-declaring source (`MigrationFragment` / `migration_fragments()`
 *     / `MigrationContribution`) contributes its own SQL literals plus every
 *     unambiguous `&str` constant it names.
 *
 * Reference side (`crates/**`, `apps/**` Rust, minus `target/` and `tests/`):
 *   `FROM|JOIN|INSERT INTO|UPDATE|DELETE FROM|TRUNCATE|ALTER TABLE|CREATE TABLE
 *   <ident>`, parsed conservatively: only string literals that look like a SQL
 *   statement are scanned, CTE names and derived-table aliases are skipped, and
 *   SQL keywords in keyword position (`FOR UPDATE`, `DO UPDATE SET`,
 *   `ON CONFLICT`, `EXTRACT(day FROM x)`, `IS DISTINCT FROM`) are not tables.
 *   Interpolated identifiers (`{table}`, `%I`, `$1`, `format!` fragments)
 *   cannot be resolved statically and are ignored.
 *
 * Failure modes:
 *   - referenced but no migration creates it   -> violation;
 *   - referenced and only a runtime `ensure_schema()` bootstrap creates it
 *     -> violation (schema authority is the migration chain) unless the table
 *     is in KNOWN_BOOTSTRAP_ONLY_TABLES, which is reported as debt;
 *   - created but never referenced             -> warning only.
 *
 * Usage:
 *   node scripts/check-sql-tables.mjs
 *   node scripts/check-sql-tables.mjs --root <repo>
 *   node scripts/check-sql-tables.mjs --fixture bad-table
 *   node scripts/check-sql-tables.mjs --fixture valid
 */
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { dirname, join, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const __dirname = dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = resolve(__dirname, "..");
const FIXTURE_ROOT = join(__dirname, "check-sql-tables.fixtures");

const args = process.argv.slice(2);

function argValue(flag) {
  const index = args.indexOf(flag);
  return index >= 0 && args[index + 1] ? args[index + 1] : null;
}

const fixtureName = argValue("--fixture");
const explicitRoot = argValue("--root");

if (fixtureName && explicitRoot) {
  console.error("check-sql-tables: pass either --fixture or --root, not both");
  process.exit(1);
}

const ROOT = fixtureName
  ? resolve(FIXTURE_ROOT, fixtureName)
  : explicitRoot
    ? resolve(explicitRoot)
    : REPO_ROOT;

/** Directories that never carry shipped SQL or shipped Rust. */
const SKIP_DIRS = new Set([
  ".git",
  ".next",
  ".turbo",
  "build",
  "dist",
  "node_modules",
  "target",
  "tests",
]);

/** Roots that carry code; fixtures mirror this layout. */
const CODE_ROOTS = ["crates", "apps"];

/** The host RLS owner keeps a `migrations/` directory but creates no table. */
const RLS_SQL_DIR = "apps/forge-admin/server/src/database/rls";

/**
 * Reviewed pre-existing debt: tables only a runtime `ensure_schema()`
 * bootstrap creates. They must be folded into a versioned migration; the gate
 * fails on a stale entry so this list cannot outlive the fix.
 */
const KNOWN_BOOTSTRAP_ONLY_TABLES = new Map();

/** Identifiers that are never a `public` table reference. */
const IGNORED_IDENTS = new Set([
  "dual",
  "excluded",
  "generate_series",
  "information_schema",
  "lateral",
  "now",
  "public",
  "unnest",
  // SQL keywords landing in identifier position after a mis-parse.
  "all",
  "and",
  "as",
  "by",
  "case",
  "conflict",
  "distinct",
  "do",
  "duplicate",
  "else",
  "end",
  "except",
  "fetch",
  "for",
  "from",
  "group",
  "having",
  "if",
  "ignore",
  "in",
  "intersect",
  "into",
  "is",
  "join",
  "key",
  "limit",
  "materialized",
  "nothing",
  "not",
  "null",
  "offset",
  "on",
  "only",
  "or",
  "order",
  "over",
  "recursive",
  "returning",
  "rows",
  "select",
  "set",
  "skip",
  "table",
  "then",
  "to",
  "union",
  "update",
  "using",
  "values",
  "when",
  "where",
  "window",
  "with",
]);

/** A literal is only scanned when it reads like a real statement. */
const SQL_STATEMENT_RE =
  /\b(?:select[\s\S]{0,4000}?\bfrom\b|insert\s+into\b|delete\s+from\b|create\s+(?:unlogged\s+|global\s+|local\s+|temp(?:orary)?\s+)*table\b|alter\s+table\b|truncate\b|update\s+[A-Za-z_"{][^;]{0,200}?\bset\b)/i;

/** `&str` constants whose body is SQL a compiled migration may carry. */
const CONST_DECL_RE = /pub\s+const\s+([A-Z][A-Z0-9_]+)\s*:\s*&str\s*=\s*(?:r#*"[\s\S]*?"#*|"(?:[^"\\]|\\.)*")/g;

/** A source that ships SQL through a compiled migration. */
const MIGRATION_SITE_RE =
  /\bMigrationFragment\b|\bmigration_fragments\s*\(|\bMigrationContribution\b|\bschema_baseline\s*\(/;

const CREATE_TABLE_RE =
  /\bCREATE\s+(?:UNLOGGED\s+|GLOBAL\s+|LOCAL\s+|TEMP(?:ORARY)?\s+)*TABLE\s+(?:IF\s+NOT\s+EXISTS\s+)?([A-Za-z_"][\w$."]*)/gi;

const REFERENCE_PATTERNS = [
  { kind: "from", re: /\bFROM\s+([A-Za-z_"][\w$."]*)/gi },
  { kind: "join", re: /\bJOIN\s+([A-Za-z_"][\w$."]*)/gi },
  { kind: "insert", re: /\bINSERT\s+INTO\s+([A-Za-z_"][\w$."]*)/gi },
  { kind: "update", re: /\bUPDATE\s+([A-Za-z_"][\w$."]*)/gi },
  { kind: "delete", re: /\bDELETE\s+FROM\s+([A-Za-z_"][\w$."]*)/gi },
  { kind: "truncate", re: /\bTRUNCATE\s+(?:TABLE\s+)?(?:ONLY\s+)?([A-Za-z_"][\w$."]*)/gi },
  {
    kind: "alter",
    re: /\bALTER\s+TABLE\s+(?:IF\s+EXISTS\s+)?(?:ONLY\s+)?([A-Za-z_"][\w$."]*)/gi,
  },
  {
    kind: "create",
    re: /\bCREATE\s+(?:UNLOGGED\s+|GLOBAL\s+|LOCAL\s+|TEMP(?:ORARY)?\s+)*TABLE\s+(?:IF\s+NOT\s+EXISTS\s+)?([A-Za-z_"][\w$."]*)/gi,
  },
];

const violations = [];
const warnings = [];

function fail(message) {
  violations.push(message);
}

function warn(message) {
  warnings.push(message);
}

function toPosix(path) {
  return path.replaceAll("\\", "/");
}

function relFromRoot(absPath) {
  return toPosix(relative(ROOT, absPath));
}

function isSkipped(relPath) {
  return relPath.split("/").some((segment) => SKIP_DIRS.has(segment));
}

/** Depth-first walk of the code roots (skips build output and test trees). */
function walkCode(visit) {
  const entries = [];
  for (const codeRoot of CODE_ROOTS) {
    const base = join(ROOT, codeRoot);
    if (existsSync(base)) entries.push(base);
  }
  const stack = [...entries];
  while (stack.length > 0) {
    const dir = stack.pop();
    let children;
    try {
      children = readdirSync(dir, { withFileTypes: true });
    } catch {
      continue;
    }
    for (const child of children) {
      const path = join(dir, child.name);
      const rel = relFromRoot(path);
      if (isSkipped(rel)) continue;
      if (child.isDirectory()) stack.push(path);
      else if (child.isFile()) visit(path, rel);
    }
  }
}

// ---------------------------------------------------------------------------
// Creation side
// ---------------------------------------------------------------------------

/** Strip quotes/schema and reject anything that is not a plain table name. */
function normalizeIdent(raw) {
  if (!raw) return null;
  const text = raw.replace(/\s+/g, "").replaceAll('"', "");
  const parts = text.split(".").filter(Boolean);
  if (parts.length === 0) return null;
  const lower = parts.map((part) => part.toLowerCase());
  // `%I`, `{table}`, `$1` and string concatenation never survive this test.
  if (!lower.every((part) => /^[a-z_][a-z0-9_]*$/.test(part))) return null;
  const name = lower[lower.length - 1];
  if (IGNORED_IDENTS.has(name)) return null;
  // `pg_*` is a system catalog, never shipped tenant schema.
  if (name.startsWith("pg_")) return null;
  // Single-character identifiers are aliases (`FROM t`) or demo placeholders
  // (`CREATE TABLE t` in the CLI sample plan), never a shipped table.
  if (name.length < 2) return null;
  // A non-`public` schema (scratch schema in tests, extension) is not the
  // shipped tenant schema.
  if (lower.length > 1 && lower[0] !== "public") {
    return null;
  }
  return name;
}

const migrationTables = new Map(); // table -> source label
const bootstrapTables = new Map(); // table -> source label
const migrationSqlFiles = new Map(); // abs path -> label

function recordCreate(target, table, label) {
  if (!target.has(table)) target.set(table, label);
}

function addMigrationSql(absPath, label) {
  if (!migrationSqlFiles.has(absPath)) migrationSqlFiles.set(absPath, label);
}

function harvestCreateTable(sql, target, label) {
  for (const match of sql.matchAll(CREATE_TABLE_RE)) {
    const table = normalizeIdent(match[1]);
    if (table) recordCreate(target, table, label);
  }
}

// ---------------------------------------------------------------------------
// Rust string literal extraction
// ---------------------------------------------------------------------------

function unescapeRust(body) {
  return body.replace(/\\(.)/g, (whole, char) => {
    switch (char) {
      case "n":
        return "\n";
      case "r":
        return "\r";
      case "t":
        return "\t";
      case "0":
        return "\0";
      case '"':
        return '"';
      case "'":
        return "'";
      case "\\":
        return "\\";
      default:
        return whole;
    }
  });
}

/** Every string literal body with its 1-based start line. */
function stringLiterals(source) {
  const out = [];
  const length = source.length;
  let index = 0;
  let line = 1;

  const advanceTo = (target) => {
    for (let cursor = index; cursor < target && cursor < length; cursor += 1) {
      if (source[cursor] === "\n") line += 1;
    }
    index = Math.min(target, length);
  };

  while (index < length) {
    const char = source[index];

    if (char === "/" && source[index + 1] === "/") {
      const newline = source.indexOf("\n", index);
      advanceTo(newline < 0 ? length : newline + 1);
      continue;
    }
    if (char === "/" && source[index + 1] === "*") {
      const end = source.indexOf("*/", index + 2);
      advanceTo(end < 0 ? length : end + 2);
      continue;
    }
    if (char === "'") {
      const charLiteral = /^'(?:\\.|[^\\'])'/.exec(source.slice(index, index + 8));
      if (charLiteral) {
        advanceTo(index + charLiteral[0].length);
        continue;
      }
      const lifetime = /^'[A-Za-z_]\w*/.exec(source.slice(index, index + 64));
      advanceTo(index + (lifetime ? lifetime[0].length : 1));
      continue;
    }

    const rawStart =
      char === "r" ? index + 1 : char === "b" && source[index + 1] === "r" ? index + 2 : -1;
    if (rawStart >= 0) {
      let cursor = rawStart;
      while (source[cursor] === "#") cursor += 1;
      if (source[cursor] === '"') {
        const closing = `"${"#".repeat(cursor - rawStart)}`;
        const end = source.indexOf(closing, cursor + 1);
        if (end < 0) break;
        out.push({ body: source.slice(cursor + 1, end), line });
        advanceTo(end + closing.length);
        continue;
      }
      advanceTo(Math.max(index + 1, cursor));
      continue;
    }

    if (char === '"') {
      let cursor = index + 1;
      let body = "";
      while (cursor < length) {
        if (source[cursor] === "\\") {
          body += unescapeRust(source.slice(cursor, cursor + 2));
          cursor += 2;
          continue;
        }
        if (source[cursor] === '"') break;
        body += source[cursor];
        cursor += 1;
      }
      out.push({ body, line });
      advanceTo(cursor + 1);
      continue;
    }

    advanceTo(index + 1);
  }
  return out;
}

// ---------------------------------------------------------------------------
// Creation collection
// ---------------------------------------------------------------------------

function collectSqlFiles() {
  walkCode((path, rel) => {
    if (!path.endsWith(".sql")) return;
    if (!/(^|\/)migrations\//.test(rel)) return;
    if (rel.startsWith(`${RLS_SQL_DIR}/`)) return;
    addMigrationSql(path, rel);
  });
}

function collectIncludeStrSql() {
  walkCode((path) => {
    if (!path.endsWith(".rs")) return;
    const source = readFileSync(path, "utf8");
    for (const match of source.matchAll(/include_str!\(\s*"([^"]+\.sql)"\s*\)/g)) {
      const target = resolve(dirname(path), match[1]);
      if (!existsSync(target)) {
        fail(`${relFromRoot(path)}: include_str!("${match[1]}") does not resolve`);
        continue;
      }
      addMigrationSql(target, `${relFromRoot(path)} include_str!(${match[1]})`);
    }
  });
}

/** Parse every collected migration SQL file for created tables. */
function collectCreatedFromSqlFiles() {
  for (const [absPath, label] of migrationSqlFiles) {
    const sql = readFileSync(absPath, "utf8").replace(/--[^\n]*/g, "");
    harvestCreateTable(sql, migrationTables, label);
  }
}

/**
 * SQL carried by compiled migrations as Rust constants. Resolve one level of
 * indirection through unambiguous `pub const NAME: &str` declarations.
 */
function collectMigrationConstSql() {
  const sources = new Map(); // rel -> {source, literals}
  const constBodies = new Map(); // NAME -> Set(body)
  const migrationSites = [];

  walkCode((path, rel) => {
    if (!path.endsWith(".rs")) return;
    const source = readFileSync(path, "utf8");
    const literals = stringLiterals(source);
    sources.set(rel, { source, literals });
    for (const match of source.matchAll(CONST_DECL_RE)) {
      if (!constBodies.has(match[1])) constBodies.set(match[1], new Set());
      constBodies.get(match[1]).add(match[0]);
    }
    if (MIGRATION_SITE_RE.test(source)) migrationSites.push(rel);
  });

  for (const rel of migrationSites) {
    const { source, literals } = sources.get(rel);
    for (const literal of literals) {
      if (!SQL_STATEMENT_RE.test(literal.body)) continue;
      harvestCreateTable(literal.body, migrationTables, `${rel}:${literal.line} (migration SQL)`);
    }
    // Follow const names this migration source assembles into a fragment.
    for (const name of new Set(source.match(/\b[A-Z][A-Z0-9_]{3,}\b/g) ?? [])) {
      const bodies = constBodies.get(name);
      if (!bodies || bodies.size !== 1) continue; // ambiguous: do not guess
      for (const declaration of bodies) {
        const [body] = stringLiterals(declaration).map((entry) => entry.body);
        if (!body || !SQL_STATEMENT_RE.test(body)) continue;
        harvestCreateTable(body, migrationTables, `${rel} -> ${name}`);
      }
    }
  }
}

/** Runtime `ensure_schema()` bootstrap SQL: not migration authority. */
function collectBootstrapSql() {
  walkCode((path, rel) => {
    if (!path.endsWith(".rs")) return;
    const source = readFileSync(path, "utf8");
    if (!/CREATE\s+TABLE/i.test(source)) return;
    for (const literal of stringLiterals(source)) {
      if (!SQL_STATEMENT_RE.test(literal.body)) continue;
      harvestCreateTable(literal.body, bootstrapTables, `${rel}:${literal.line}`);
    }
  });
}

// ---------------------------------------------------------------------------
// Reference side
// ---------------------------------------------------------------------------

/** CTE names of a literal that begins with `WITH` (they are not tables). */
function cteNames(sql) {
  const trimmed = sql.replace(/^\s*(?:(?:--[^\n]*\n)|\/\*[\s\S]*?\*\/|\s)*/, "");
  if (!/^with\b/i.test(trimmed)) return new Set();
  const names = new Set();
  for (const match of trimmed.matchAll(
    /(?:\bwith\b|,)\s*(?:recursive\s+)?([A-Za-z_]\w*)\s*(?:\([^)]*\)\s*)?as\b/gi,
  )) {
    names.add(match[1].toLowerCase());
  }
  return names;
}

/** Keyword positions that are not table references. */
function isKeywordPosition(kind, sql, index, ident) {
  const before = sql.slice(Math.max(0, index - 40), index).toLowerCase();
  if (kind === "update") {
    // `FOR UPDATE`, `DO UPDATE SET`, `BEFORE UPDATE ON`
    if (/(?:for|do|before|after|of)\s+$/.test(before)) return true;
    if (ident === "set" || ident === "on") return true;
  }
  if (kind === "from") {
    // `EXTRACT(day FROM x)`, `substring(x FROM 1)`, `trim(... FROM x)`.
    if (/(?:extract|substring|trim|position|overlay)\s*\([^()]*$/i.test(before)) return true;
    // `a IS DISTINCT FROM b`
    if (/distinct\s*$/i.test(before)) return true;
  }
  if (kind === "delete" && /on\s+delete\s*$/i.test(before)) return true;
  if (kind === "truncate" && /on\s+truncate\s*$/i.test(before)) return true;
  return false;
}

/**
 * `FROM`/`JOIN` sit next to English prose in log and error strings. A target is
 * only accepted when it is schema-qualified, already known to the schema, or
 * snake_case like every shipped table; otherwise it is prose, not a table.
 */
function isPlausibleTable(kind, ident, sql, match) {
  if (kind !== "from" && kind !== "join") return true;
  const after = sql.slice(match.index + match[0].length);
  if (/^\s*\(/.test(after)) return false; // set-returning function in FROM
  if (/[."]/.test(match[1])) return true; // schema-qualified / quoted
  if (migrationTables.has(ident) || bootstrapTables.has(ident)) return true;
  return ident.includes("_");
}

const references = new Map(); // table -> Set("path:line")

function scanRustFile(path, rel) {
  const source = readFileSync(path, "utf8");
  if (!SQL_STATEMENT_RE.test(source)) return;
  for (const literal of stringLiterals(source)) {
    const sql = literal.body;
    if (!SQL_STATEMENT_RE.test(sql)) continue;
    const ctes = cteNames(sql);
    const where = `${rel}:${literal.line}`;
    for (const { kind, re } of REFERENCE_PATTERNS) {
      re.lastIndex = 0;
      let match;
      while ((match = re.exec(sql)) !== null) {
        const table = normalizeIdent(match[1]);
        if (!table) continue;
        if (ctes.has(table)) continue;
        if (isKeywordPosition(kind, sql, match.index, table)) continue;
        if (!isPlausibleTable(kind, table, sql, match)) continue;
        if (!references.has(table)) references.set(table, new Set());
        references.get(table).add(where);
      }
    }
  }
}

function scanRustSources() {
  walkCode((path, rel) => {
    if (path.endsWith(".rs")) scanRustFile(path, rel);
  });
}

// ---------------------------------------------------------------------------
// Verdict
// ---------------------------------------------------------------------------

function compare() {
  for (const [table, places] of [...references].sort(([a], [b]) => a.localeCompare(b))) {
    const list = [...places].sort();
    const shown = list.slice(0, 4).join(", ");
    const more = list.length > 4 ? ` (+${list.length - 4} more)` : "";
    if (migrationTables.has(table)) continue;

    const bootstrap = bootstrapTables.get(table);
    if (!bootstrap) {
      fail(`\`${table}\` is referenced but no shipped migration creates it (${shown}${more})`);
      continue;
    }
    const debt = KNOWN_BOOTSTRAP_ONLY_TABLES.get(table);
    if (debt) {
      warn(
        `${table}: known schema-authority debt - ${debt} (referenced at ${shown}${more})`,
      );
      continue;
    }
    fail(
      `\`${table}\` is created only by runtime bootstrap SQL, not by a shipped migration ` +
        `(${bootstrap}; referenced at ${shown}${more})`,
    );
  }

  for (const table of KNOWN_BOOTSTRAP_ONLY_TABLES.keys()) {
    if (migrationTables.has(table)) {
      warn(
        `stale debt entry: \`${table}\` is now created by a migration - remove it from KNOWN_BOOTSTRAP_ONLY_TABLES`,
      );
    } else if (!references.has(table)) {
      warn(
        `stale debt entry: \`${table}\` is no longer referenced - remove it from KNOWN_BOOTSTRAP_ONLY_TABLES`,
      );
    }
  }
}

function reportUnreferenced() {
  const created = new Set([...migrationTables.keys(), ...bootstrapTables.keys()]);
  const orphans = [...created].filter((table) => !references.has(table)).sort();
  if (orphans.length === 0) return;
  warn(
    `${orphans.length} created table(s) are never referenced from Rust SQL: ${orphans.join(", ")}`,
  );
}

function main() {
  if (!existsSync(ROOT)) {
    console.error(`unknown fixture/root: ${ROOT}`);
    process.exit(1);
  }
  collectSqlFiles();
  collectIncludeStrSql();
  collectCreatedFromSqlFiles();
  collectMigrationConstSql();
  collectBootstrapSql();

  if (migrationSqlFiles.size === 0) {
    fail(`no migration SQL found below ${toPosix(ROOT)}/{${CODE_ROOTS.join(",")}}`);
  }
  if (migrationTables.size === 0) {
    fail("shipped migrations create no table (parser or layout problem)");
  }

  scanRustSources();
  compare();
  reportUnreferenced();

  for (const message of warnings) console.log(`warning: ${message}`);

  if (violations.length > 0) {
    console.error("check-sql-tables violations:");
    for (const message of violations) console.error(`  ${message}`);
    process.exit(1);
  }
  const label = fixtureName ? `fixture OK: ${fixtureName}` : "OK";
  console.log(
    `check-sql-tables ${label} (migrated=${migrationTables.size}, ` +
      `bootstrap-sql=${bootstrapTables.size}, referenced=${references.size})`,
  );
}

main();
