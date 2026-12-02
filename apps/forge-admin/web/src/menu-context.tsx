/* eslint-disable react-refresh/only-export-components */
import {
  fetchMenuTree,
  flattenMenus,
  toNavTree,
  type Locale,
  type MenuItem,
  type MenuNode,
  type NavNode,
} from "@forge/admin-core";
import { useGetIdentity } from "@refinedev/core";
import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useState,
  type ReactNode,
} from "react";
import { useTranslation } from "react-i18next";
import { client } from "./forge-client";
import { componentRegistry } from "./plugins/registry";

export type FlatMenu = MenuItem;

type MenuCtx = {
  tree: MenuNode[];
  nav: NavNode[];
  flat: FlatMenu[] | null;
  reload: () => Promise<void>;
};

const Ctx = createContext<MenuCtx>({
  tree: [],
  nav: [],
  flat: null,
  reload: async () => {},
});

const isKnown = (componentKey: string) => Boolean(componentRegistry[componentKey]);

export function MenuProvider({ children }: { children: ReactNode }) {
  const [tree, setTree] = useState<MenuNode[]>([]);
  const [flat, setFlat] = useState<FlatMenu[] | null>(null);
  const { data: identity } = useGetIdentity<{ id?: string }>();
  const { i18n } = useTranslation();
  const locale = i18n.language as Locale;

  const reload = useCallback(async () => {
    try {
      setTree(await fetchMenuTree(client));
    } catch {
      setTree([]);
      setFlat([]);
    }
  }, []);

  useEffect(() => {
    let cancelled = false;
    void reload().then(() => {
      if (cancelled) return;
      // tree state settles on the next render; flat is derived below
    });
    return () => {
      cancelled = true;
    };
  }, [identity?.id, reload]);

  useEffect(() => {
    setFlat(flattenMenus(tree, { locale, isKnown }));
  }, [tree, locale]);

  const nav = useMemo(() => toNavTree(tree, locale, isKnown), [tree, locale]);

  const value = useMemo(() => ({ tree, nav, flat, reload }), [tree, nav, flat, reload]);

  return <Ctx.Provider value={value}>{children}</Ctx.Provider>;
}

export function useMenus() {
  return useContext(Ctx);
}
