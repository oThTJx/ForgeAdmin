#!/usr/bin/env node
import { readdirSync, readFileSync, statSync } from "node:fs";
import path from "node:path";

const root = path.resolve(process.argv[2] ?? "src");
const sourceExtensions = new Set([".ts", ".tsx"]);
const directRead = /\b(?:adminApi\.[A-Za-z0-9_$.]+|client\.get)\b/;
const exceptions = new Set(["app/routes/login.tsx"]);

function filesUnder(directory) {
  if (!statSync(directory, { throwIfNoEntry: false })?.isDirectory()) return [];
  return readdirSync(directory, { withFileTypes: true }).flatMap((entry) => {
    const target = path.join(directory, entry.name);
    return entry.isDirectory() ? filesUnder(target) : [target];
  });
}

function callBody(source, openParen) {
  let depth = 0;
  let quote = null;
  let escaped = false;
  let lineComment = false;
  let blockComment = false;

  for (let index = openParen; index < source.length; index += 1) {
    const char = source[index];
    const next = source[index + 1];
    if (lineComment) {
      if (char === "\n") lineComment = false;
      continue;
    }
    if (blockComment) {
      if (char === "*" && next === "/") {
        blockComment = false;
        index += 1;
      }
      continue;
    }
    if (quote) {
      if (escaped) {
        escaped = false;
      } else if (char === "\\") {
        escaped = true;
      } else if (char === quote) {
        quote = null;
      }
      continue;
    }
    if (char === "/" && next === "/") {
      lineComment = true;
      index += 1;
      continue;
    }
    if (char === "/" && next === "*") {
      blockComment = true;
      index += 1;
      continue;
    }
    if (char === '"' || char === "'" || char === "`") {
      quote = char;
      continue;
    }
    if (char === "(") depth += 1;
    if (char === ")") {
      depth -= 1;
      if (depth === 0) return source.slice(openParen, index + 1);
    }
  }
  return source.slice(openParen);
}

const files = [
  ...filesUnder(path.join(root, "pages")),
  ...filesUnder(path.join(root, "admin", "modules")),
  ...filesUnder(path.join(root, "modules")),
].filter((file) => sourceExtensions.has(path.extname(file)));

const violations = [];
for (const file of files) {
  const relative = path.relative(root, file).split(path.sep).join("/");
  if (exceptions.has(relative)) continue;
  const source = readFileSync(file, "utf8");
  const matcher = /\buseEffect\s*\(/g;
  let match;
  while ((match = matcher.exec(source))) {
    const openParen = source.indexOf("(", match.index);
    const before = source.slice(Math.max(0, match.index - 240), match.index);
    if (before.includes("query-boundary-exception:")) continue;
    const body = callBody(source, openParen);
    if (directRead.test(body)) {
      const line = source.slice(0, match.index).split("\n").length;
      violations.push(`${relative}:${line}`);
    }
  }
}

if (violations.length) {
  console.error(
    "Query boundary violation(s): move server reads from useEffect to TanStack Query.",
  );
  for (const violation of violations) console.error(`- ${violation}`);
  process.exit(1);
}

console.log("QUERY BOUNDARIES OK.");
