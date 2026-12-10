import fs from "node:fs";
import path from "node:path";
import { describe, expect, it } from "vitest";
import { contrastRatio } from "../../src/styles/theme-color";

const TOKENS = path.resolve(process.cwd(), "src/styles/tokens.css");
const SRC = path.resolve(process.cwd(), "src");

function readTokens(): string {
  return fs.readFileSync(TOKENS, "utf8");
}

function tokenInBlock(
  css: string,
  blockSelector: string | null,
  name: string,
): string {
  const block =
    blockSelector == null
      ? css
      : css.match(
          new RegExp(
            `${blockSelector.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}\\s*\\{([\\s\\S]*?)\\n\\}`,
          ),
        )?.[1];
  if (!block && blockSelector) throw new Error(`missing block ${blockSelector}`);
  const source = block ?? css;
  const match = source.match(
    new RegExp(
      `${name}:\\s*((?:#[0-9a-fA-F]{3,8})|(?:oklch\\([^)]*\\))|(?:\\d+(?:\\.\\d+)?px))`,
    ),
  );
  if (!match) throw new Error(`missing token ${name} in ${blockSelector ?? ":root"}`);
  return match[1];
}

function walk(dir: string, out: string[] = []): string[] {
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const target = path.join(dir, entry.name);
    if (entry.isDirectory()) walk(target, out);
    else if (/\.tsx$/.test(entry.name) && !/\.test\./.test(entry.name)) out.push(target);
  }
  return out;
}

function hasVisibleLabel(body: string): boolean {
  // `{t("…")}` / `{action.label}` are visible labels even with no raw text.
  if (/\{(?!\s*\})[\s\S]*?\}/.test(body)) return true;
  const stripped = body
    .replace(/\{[\s\S]*?\}/g, " ")
    .replace(/<[^>]+>/g, " ")
    .replace(/\s+/g, " ")
    .trim();
  return /[A-Za-z0-9\u4e00-\u9fff]/.test(stripped);
}

/** Parse `<Button>` tags without stopping at nested `/>` inside `icon={...}`. */
function findButtons(text: string): Array<{ attrs: string; body: string | null }> {
  const results: Array<{ attrs: string; body: string | null }> = [];
  let i = 0;
  while (i < text.length) {
    const start = text.indexOf("<Button", i);
    if (start < 0) break;
    let j = start + "<Button".length;
    let brace = 0;
    while (j < text.length) {
      const ch = text[j];
      if (ch === "{") brace += 1;
      else if (ch === "}") brace -= 1;
      else if (brace === 0 && ch === "/" && text[j + 1] === ">") {
        results.push({ attrs: text.slice(start + "<Button".length, j), body: null });
        j += 2;
        break;
      } else if (brace === 0 && ch === ">") {
        const close = text.indexOf("</Button>", j + 1);
        if (close < 0) {
          j = text.length;
          break;
        }
        results.push({
          attrs: text.slice(start + "<Button".length, j),
          body: text.slice(j + 1, close),
        });
        j = close + "</Button>".length;
        break;
      }
      j += 1;
    }
    i = j;
  }
  return results;
}

describe("contrast and target floors", () => {
  it("keeps --fa-text-3 AA on surface and card for light and dark themes", () => {
    const css = readTokens();
    const lightText = tokenInBlock(css, null, "--fa-text-3");
    const lightSurface = tokenInBlock(css, null, "--fa-surface");
    const lightCard = tokenInBlock(css, null, "--fa-card-bg");
    expect(contrastRatio(lightText, lightSurface)).toBeGreaterThanOrEqual(4.5);
    expect(contrastRatio(lightText, lightCard)).toBeGreaterThanOrEqual(4.5);

    const darkText = tokenInBlock(css, '[data-theme="dark"]', "--fa-text-3");
    const darkSurface = tokenInBlock(css, '[data-theme="dark"]', "--fa-surface");
    const darkCard = tokenInBlock(css, '[data-theme="dark"]', "--fa-card-bg");
    expect(contrastRatio(darkText, darkSurface)).toBeGreaterThanOrEqual(4.5);
    expect(contrastRatio(darkText, darkCard)).toBeGreaterThanOrEqual(4.5);
  });

  it("keeps the default control height at or above 32px", () => {
    const css = readTokens();
    const md = tokenInBlock(css, null, "--fa-control-h-md");
    const collapsed = tokenInBlock(css, null, "--fa-sider-collapsed-item");
    expect(Number.parseInt(md, 10)).toBeGreaterThanOrEqual(32);
    expect(Number.parseInt(collapsed, 10)).toBeGreaterThanOrEqual(32);
  });

  it("requires aria-label on icon-only Buttons in layout and ui shells", () => {
    const roots = [path.join(SRC, "layout"), path.join(SRC, "ui")];
    const offenders: string[] = [];
    for (const root of roots) {
      if (!fs.existsSync(root)) continue;
      for (const file of walk(root)) {
        const text = fs.readFileSync(file, "utf8");
        for (const button of findButtons(text)) {
          if (!/\bicon\s*=/.test(button.attrs)) continue;
          if (/\baria-label\s*=/.test(button.attrs)) continue;
          if (button.body != null && hasVisibleLabel(button.body)) continue;
          offenders.push(
            `${path.relative(SRC, file).replace(/\\/g, "/")}: icon-only Button missing aria-label`,
          );
        }
      }
    }
    expect(offenders).toEqual([]);
  });

  it("honours prefers-reduced-motion by zeroing the duration token", () => {
    const css = fs.readFileSync(path.resolve(process.cwd(), "src/styles.css"), "utf8");
    expect(css).toMatch(/@media\s*\(\s*prefers-reduced-motion:\s*reduce\s*\)/);
    expect(css).toMatch(/--fa-duration:\s*0ms/);
  });
});
