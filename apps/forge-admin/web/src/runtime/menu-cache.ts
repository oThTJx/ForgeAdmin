import type { MenuNode } from "@/core/menu/model";

type MenuStorage = Pick<Storage, "getItem" | "setItem" | "removeItem">;

/**
 * v6 keys the tree by user + session tenant + session product. v5 entries are
 * deliberately unread (no cross-tenant fallback); stale v5 keys are left for
 * the browser to evict.
 */
const V6_PREFIX = "forge_menu_tree:v6:";
const MENU_TYPES: ReadonlySet<string> = new Set(["dir", "menu", "link"]);

const cacheKey = (
  userId: string,
  tenantId?: string | null,
  productId?: string | null,
) => `${V6_PREFIX}${userId}:${tenantId ?? "none"}:${productId ?? "none"}`;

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
  tenantId?: string | null,
  productId?: string | null,
): MenuNode[] | null {
  if (!storage) return null;
  try {
    const key = cacheKey(userId, tenantId, productId);
    const raw = storage.getItem(key);
    if (!raw) return null;
    const tree = sanitizeTree(JSON.parse(raw));
    if (!tree) {
      storage.removeItem(key);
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
  tenantId?: string | null,
  productId?: string | null,
): void {
  if (!storage) return;
  if (!sanitizeTree(tree)) return;
  try {
    storage.setItem(cacheKey(userId, tenantId, productId), JSON.stringify(tree));
  } catch {
    /* quota exceeded or private mode */
  }
}

export function clearCachedMenuTree(
  storage: MenuStorage | null | undefined,
  userId: string,
  tenantId?: string | null,
  productId?: string | null,
): void {
  if (!storage) return;
  try {
    storage.removeItem(cacheKey(userId, tenantId, productId));
  } catch {
    /* private mode */
  }
}
