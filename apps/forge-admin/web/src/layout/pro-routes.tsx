import type { NavNode } from "@/core/menu/runtime";
import type { ReactNode } from "react";
import { MenuIcon } from "@/ui/icon";

export type ProRoute = {
  path?: string;
  name?: string;
  icon?: ReactNode;
  routes?: ProRoute[];
};

export function toProRoutes(nodes: NavNode[], depth = 0): ProRoute[] {
  return nodes.map((node) => ({
    // Group nodes need a stable key for ProLayout; `dir:` paths are not navigable.
    path: node.path ?? node.key,
    name: node.title,
    // First-level rows always reserve a glyph rail. Nested rows only render a
    // glyph when the menu explicitly configures one.
    icon:
      depth === 0 || node.icon ? <MenuIcon icon={node.icon} /> : undefined,
    routes: node.children?.length
      ? toProRoutes(node.children, depth + 1)
      : undefined,
  }));
}
