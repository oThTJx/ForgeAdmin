import type { MenuNode } from "@/admin/shell/types";

type MenuStorage = Pick<Storage, "getItem" | "setItem" | "removeItem">;

const KEY_PREFIX = "forge_menu_tree:";

const keyFor = (userId: string) => `${KEY_PREFIX}${userId}`;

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
  try {
    const raw = storage.getItem(keyFor(userId));
    if (!raw) return null;
    const parsed: unknown = JSON.parse(raw);
    return Array.isArray(parsed) ? (parsed as MenuNode[]) : null;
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
  try {
    storage.setItem(keyFor(userId), JSON.stringify(tree));
  } catch {
    /* quota exceeded or private mode */
  }
}

export function clearCachedMenuTree(
  storage: MenuStorage | null | undefined,
  userId: string,
): void {
  try {
    storage?.removeItem(keyFor(userId));
  } catch {
    /* private mode */
  }
}
