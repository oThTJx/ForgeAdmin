/* eslint-disable react-refresh/only-export-components */
import {
  fetchMenuTree,
  flattenMenus,
  toNavTree,
  type Locale,
  type MenuItem,
  type MenuNode,
  type NavNode,
} from "@/admin";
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
import { componentRegistry } from "./registry";

export type FlatMenu = MenuItem;

type MenuCtx = {
  tree: MenuNode[];
  nav: NavNode[];
  flat: FlatMenu[] | null;
  loading: boolean;
  error: string | null;
  reload: () => Promise<void>;
};

const Ctx = createContext<MenuCtx>({
  tree: [],
  nav: [],
  flat: null,
  loading: false,
  error: null,
  reload: async () => {},
});

const isKnown = (componentKey: string) => Boolean(componentRegistry[componentKey]);

export function MenuProvider({ children }: { children: ReactNode }) {
  const [tree, setTree] = useState<MenuNode[]>([]);
  const [flat, setFlat] = useState<FlatMenu[] | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const { data: identity } = useGetIdentity<{ id?: string }>();
  const { i18n } = useTranslation();
  const locale = i18n.language as Locale;
  const userId = identity?.id;

  const reload = useCallback(async () => {
    if (!userId) {
      setTree([]);
      setFlat([]);
      setError(null);
      setLoading(false);
      return;
    }
    setLoading(true);
    try {
      const next = await fetchMenuTree(client);
      setError(null);
      setTree(next);
    } catch (reason) {
      setTree([]);
      setFlat([]);
      setError(reason instanceof Error ? reason.message : String(reason));
    } finally {
      setLoading(false);
    }
  }, [userId]);

  useEffect(() => {
    // Only fetch after identity is known — never on the guest/login path.
    if (!userId) {
      setTree([]);
      setFlat([]);
      return;
    }
    let cancelled = false;
    void reload().then(() => {
      if (cancelled) return;
    });
    return () => {
      cancelled = true;
    };
  }, [userId, reload]);

  useEffect(() => {
    setFlat(flattenMenus(tree, { locale, isKnown }));
  }, [tree, locale]);

  const nav = useMemo(() => toNavTree(tree, locale, isKnown), [tree, locale]);

  const value = useMemo(
    () => ({ tree, nav, flat, loading, error, reload }),
    [tree, nav, flat, loading, error, reload],
  );

  return <Ctx.Provider value={value}>{children}</Ctx.Provider>;
}

export function useMenus() {
  return useContext(Ctx);
}
