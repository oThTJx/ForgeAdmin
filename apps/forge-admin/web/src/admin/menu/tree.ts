import type { MenuItem, MenuNode } from "../shell/types";

export type { MenuItem, MenuNode };

function normalizePath(path: string): string {
  return path.startsWith("/") ? path : `/${path}`;
}

export function fetchMenuTree(client: {
  get: <T>(path: string) => Promise<T>;
}): Promise<MenuNode[]> {
  return client
    .get<{ data: MenuNode[] }>("/admin/menus/tree")
    .then((body) => body.data ?? []);
}

/** Flatten leaf menus; `isKnown` drops component keys the shell cannot render. */
export function flattenMenus(
  nodes: MenuNode[],
  options: {
    isKnown?: (componentKey: string) => boolean;
    out?: MenuItem[];
    parentPath?: string;
  } = {},
): MenuItem[] {
  const out = options.out ?? [];
  for (const node of nodes) {
    if (
      node.menu_type === "menu" &&
      node.path &&
      node.component_key &&
      (!options.isKnown || options.isKnown(node.component_key))
    ) {
      out.push({
        path: normalizePath(node.path),
        title: node.title,
        titleI18n: node.title_i18n ?? undefined,
        componentKey: node.component_key,
        iconKey: "folder",
        parentPath: options.parentPath,
        permission: node.permission,
        sort: node.sort,
      });
    }
    if (node.children?.length) {
      flattenMenus(node.children, {
        ...options,
        out,
        parentPath: node.path ? normalizePath(node.path) : options.parentPath,
      });
    }
  }
  return out;
}

export { normalizePath };
