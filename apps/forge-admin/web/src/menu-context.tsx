/* eslint-disable react-refresh/only-export-components */
import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useState,
  type ReactNode,
} from "react";
import { useGetIdentity } from "@refinedev/core";
import { api, type MenuNode } from "./api";
import { componentRegistry } from "./plugins/registry";

export type FlatMenu = {
  path: string;
  title: string;
  title_i18n?: Record<string, string> | null;
  component_key: string;
};

type MenuCtx = {
  tree: MenuNode[];
  flat: FlatMenu[] | null;
  reload: () => Promise<void>;
};

const Ctx = createContext<MenuCtx>({
  tree: [],
  flat: null,
  reload: async () => {},
});

export function flattenMenus(
  nodes: MenuNode[],
  out: FlatMenu[] = [],
): FlatMenu[] {
  for (const n of nodes) {
    if (
      n.menu_type === "menu" &&
      n.path &&
      n.component_key &&
      componentRegistry[n.component_key]
    ) {
      out.push({
        path: n.path.startsWith("/") ? n.path : `/${n.path}`,
        title: n.title,
        title_i18n: n.title_i18n ?? undefined,
        component_key: n.component_key,
      });
    }
    if (n.children?.length) flattenMenus(n.children, out);
  }
  return out;
}

export function MenuProvider({ children }: { children: ReactNode }) {
  const [tree, setTree] = useState<MenuNode[]>([]);
  const [flat, setFlat] = useState<FlatMenu[] | null>(null);
  const { data: identity } = useGetIdentity<{ id?: string }>();

  const reload = useCallback(async () => {
    // Cookie session: probe via menus/tree (401 → empty).
    try {
      const body = await api<{ data: MenuNode[] }>("/admin/menus/tree");
      const nodes = body.data ?? [];
      setTree(nodes);
      setFlat(flattenMenus(nodes));
    } catch {
      setTree([]);
      setFlat([]);
    }
  }, []);

  // Single owner of menus/tree. GET coalescing in api() collapses StrictMode remount.
  useEffect(() => {
    let cancelled = false;
    void reload().catch(() => {
      if (!cancelled) setFlat((prev) => prev ?? []);
    });
    return () => {
      cancelled = true;
    };
  }, [identity?.id, reload]);

  const value = useMemo(
    () => ({ tree, flat, reload }),
    [tree, flat, reload],
  );

  return <Ctx.Provider value={value}>{children}</Ctx.Provider>;
}

export function useMenus() {
  return useContext(Ctx);
}
