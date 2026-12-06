/**
 * Shared Playwright Chromium launch for ui-*.mjs smoke / golden path scripts.
 * Prefers UI_EDGE / UI_CHROME, then common Windows Edge/Chrome, then Linux Chromium.
 */
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { chromium } from "playwright-core";

const CANDIDATES = [
  process.env.UI_EDGE,
  process.env.UI_CHROME,
  process.env.CHROME_PATH,
  "C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe",
  "C:/Program Files/Microsoft/Edge/Application/msedge.exe",
  "C:/Program Files/Google/Chrome/Application/chrome.exe",
  "C:/Program Files (x86)/Google/Chrome/Application/chrome.exe",
  "/usr/bin/google-chrome",
  "/usr/bin/google-chrome-stable",
  "/usr/bin/chromium",
  "/usr/bin/chromium-browser",
  "/snap/bin/chromium",
].filter(Boolean);

export function resolveBrowserExecutable() {
  for (const candidate of CANDIDATES) {
    try {
      if (fs.existsSync(candidate)) return candidate;
    } catch {
      /* ignore */
    }
  }
  throw new Error(
    "No Chromium/Chrome/Edge found. Set UI_EDGE or UI_CHROME to an absolute browser path.",
  );
}

export function defaultShotsDir() {
  if (process.env.UI_SHOTS) return process.env.UI_SHOTS;
  // Prefer repo-local .dev (works on Windows + Linux CI).
  return path.resolve(process.cwd(), "../../../.dev/shots");
}

export async function launchBrowser(options = {}) {
  const executablePath = options.executablePath ?? resolveBrowserExecutable();
  return chromium.launch({
    executablePath,
    headless: options.headless ?? true,
  });
}

export function defaultCredentials() {
  return {
    user: process.env.UI_USER ?? "admin",
    pass: process.env.UI_PASS ?? process.env.FORGE_ADMIN_PASSWORD ?? "Admin12345",
    base: process.env.UI_BASE ?? "http://127.0.0.1:5180",
  };
}

export { os, path };
