#!/usr/bin/env node
import { spawnSync } from "node:child_process";
import path from "node:path";
import process from "node:process";
import { fileURLToPath } from "node:url";

const script = path.join(
  path.dirname(fileURLToPath(import.meta.url)),
  "generate-module-registry.mjs",
);
const result = spawnSync(process.execPath, [script, "--check"], {
  stdio: "inherit",
});
process.exit(result.status ?? 1);
