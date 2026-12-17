/**
 * Strip `#[cfg(feature = "<cfgFeature>")]`-gated Rust items from source text.
 *
 * Used by scripts/check-admin-frontends.mjs so menu-seed scanning follows the
 * SKU's compiled feature set (e.g. console seeds are absent in a product SKU).
 * String-, line-comment- and block-comment-aware; handles `{ ... }` blocks and
 * semicolon-terminated items (`const`/`static`/`use`).
 */
export function stripCfgFeatureItems(source, cfgFeature) {
  const marker = `#[cfg(feature = "${cfgFeature}")]`;
  let out = "";
  let cursor = 0;
  while (true) {
    const start = source.indexOf(marker, cursor);
    if (start < 0) {
      out += source.slice(cursor);
      break;
    }
    out += source.slice(cursor, start);
    let i = start + marker.length;
    while (i < source.length && /\s/.test(source[i])) i++;
    let depth = 0;
    while (i < source.length) {
      const ch = source[i];
      if (ch === "/" && source[i + 1] === "/") {
        const nl = source.indexOf("\n", i);
        i = nl < 0 ? source.length : nl + 1;
        continue;
      }
      if (ch === "/" && source[i + 1] === "*") {
        const end = source.indexOf("*/", i + 2);
        i = end < 0 ? source.length : end + 2;
        continue;
      }
      if (ch === '"') {
        i++;
        while (i < source.length) {
          if (source[i] === "\\") {
            i += 2;
            continue;
          }
          if (source[i] === '"') {
            i++;
            break;
          }
          i++;
        }
        continue;
      }
      if (ch === "(" || ch === "[" || ch === "{") {
        depth++;
        i++;
        continue;
      }
      if (ch === ")" || ch === "]" || ch === "}") {
        depth--;
        i++;
        if (depth === 0 && (ch === "}" || ch === ";")) break;
        continue;
      }
      if (ch === ";" && depth === 0) {
        i++;
        break;
      }
      i++;
    }
    cursor = i;
  }
  return out;
}
