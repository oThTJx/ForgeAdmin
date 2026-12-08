import type { MenuNode } from "@/admin/menu/model";

type MenuStorage = Pick<Storage, "getItem" | "setItem" | "removeItem">;

const V2_PREFIX = "forge_menu_tree:v2:";
const LEGACY_PREFIX = "forge_menu_tree:";
const MENU_TYPES: ReadonlySet<string> = new Set(["dir", "menu", "link"]);

const v2Key = (userId: string) => `${V2_PREFIX}${userId}`;
const legacyKey = (userId: string) => `${LEGACY_PREFIX}${userId}`;

function isBool(value: unknown): value is boolean {
  return typeof value === "boolean";
}

function isMenuNodeShape(value: unknown): value is MenuNode {
  if (!value || typeof value !== "object") return false;
  const row = value as Record<string, unknown>;
  if (
    typeof row.id !== "string" ||
    typeof row.title !== "string" ||
    typeof row.menu_type !== "string" ||
    !MENU_TYPES.has(row.menu_type) ||
    typeof row.sort !== "number" ||
    !Number.isFinite(row.sort)
  ) {
    return false;
  }
  if (
    !isBool(row.enabled) ||
    !isBool(row.visible) ||
    !isBool(row.keep_alive) ||
    !isBool(row.iframe) ||
    !isBool(row.fixed_tab) ||
    !isBool(row.hide_tab) ||
    !isBool(row.always_show) ||
    !isBool(row.badge_dot)
  ) {
    return false;
  }
  if (row.children !== undefined) {
    if (!Array.isArray(row.children) || !row.children.every(isMenuNodeShape)) {
      return false;
    }
  }
  return true;
}

function sanitizeTree(parsed: unknown): MenuNode[] | null {
  if (!Array.isArray(parsed)) return null;
  if (!parsed.every(isMenuNodeShape)) return null;
  return parsed as MenuNode[];
}

function purgeLegacy(storage: MenuStorage, userId: string): void {
  try {
    storage.removeItem(legacyKey(userId));
    storage.removeItem(`${LEGACY_PREFIX}v1:${userId}`);
  } catch {
    /* private mode */
  }
}

export function browserMenuStorage(): MenuStorage | null {
  try {
    return window.localStorage;
  } catch {
    return null;
  }
}

export function readCachedMenuTree(
  storage: MenuStorage | null | undefined,
  userId: string,
): MenuNode[] | null {
  if (!storage) return null;
  purgeLegacy(storage, userId);
  try {
    const raw = storage.getItem(v2Key(userId));
    if (!raw) return null;
    const tree = sanitizeTree(JSON.parse(raw));
    if (!tree) {
      storage.removeItem(v2Key(userId));
      return null;
    }
    return tree;
  } catch {
    return null;
  }
}

export function writeCachedMenuTree(
  storage: MenuStorage | null | undefined,
  userId: string,
  tree: MenuNode[],
): void {
  if (!storage) return;
  if (!sanitizeTree(tree)) return;
  try {
    purgeLegacy(storage, userId);
    storage.setItem(v2Key(userId), JSON.stringify(tree));
  } catch {
    /* quota exceeded or private mode */
  }
}

export function clearCachedMenuTree(
  storage: MenuStorage | null | undefined,
  userId: string,
): void {
  if (!storage) return;
  try {
    storage.removeItem(v2Key(userId));
    purgeLegacy(storage, userId);
  } catch {
    /* private mode */
  }
}
