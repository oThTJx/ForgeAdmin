import { useIdentity } from "@/core/auth/identity";
import { sessionScopeTenantId } from "@/core/auth/session-scope";
import {
  fetchMenuTree,
  flattenMenus,
  toNavTree,
  type MenuItem,
  type MenuNode,
  type NavNode,
} from "@/core/menu/runtime";
import { type Locale } from "@/core/platform/types";
import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { useTranslation } from "react-i18next";
import { client } from "@/runtime/forge-client";
import { hasComponent } from "@/runtime/registry-handle";
import { useMessagingUnreadCount } from "@/runtime/use-messaging-unread";
import {
  browserMenuStorage,
  readCachedMenuTree,
  writeCachedMenuTree,
} from "@/runtime/menu-cache";

export type FlatMenu = MenuItem;

type MenuCtx = {
  tree: MenuNode[];
  nav: NavNode[];
  flat: FlatMenu[] | null;
  loading: boolean;
  error: string | null;
  reload: () => Promise<void>;
  unreadCount: number;
};

const Ctx = createContext<MenuCtx>({
  tree: [],
  nav: [],
  flat: null,
  loading: false,
  error: null,
  reload: async () => {},
  unreadCount: 0,
});

const isKnown = (componentKey: string) => hasComponent(componentKey);

export function MenuProvider({ children }: { children: ReactNode }) {
  const [tree, setTree] = useState<MenuNode[]>([]);
  const [flat, setFlat] = useState<FlatMenu[] | null>(null);
  // Starts true: identity resolution has not produced a menu tree yet.
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [appTitles, setAppTitles] = useState<Record<string, string>>({});
  const requestSeq = useRef(0);
  const { data: identity, isLoading: identityLoading } = useIdentity();
  const { i18n } = useTranslation();
  const locale = i18n.language as Locale;
  const userId = identity?.id;
  const tenantId = sessionScopeTenantId(identity);
  const productId = identity?.product_id ?? null;
  const productApps =
    identity?.products?.find((product) => product.id === identity.product_id)?.apps ?? [];
  const groupApps = productApps.length > 1;
  const unreadQuery = useMessagingUnreadCount(Boolean(userId));
  const unreadCount = unreadQuery.data ?? 0;

  const reload = useCallback(async () => {
    if (!userId) {
      requestSeq.current += 1;
      setTree([]);
      setFlat([]);
      setError(null);
      setLoading(false);
      return;
    }
    const seq = ++requestSeq.current;
    setLoading(true);
    try {
      const next = await fetchMenuTree(client);
      if (seq !== requestSeq.current) return;
      setError(null);
      setTree(next);
      writeCachedMenuTree(browserMenuStorage(), userId, next, tenantId, productId);
    } catch (reason) {
      if (seq !== requestSeq.current) return;
      // Stale-while-revalidate: keep the last good tree so a background
      // refresh failure never blanks the shell.
      setError(reason instanceof Error ? reason.message : String(reason));
    } finally {
      if (seq === requestSeq.current) setLoading(false);
    }
  }, [userId, tenantId, productId]);

  useEffect(() => {
    // Only fetch after identity is known — never on the guest/login path.
    if (!userId) {
      setTree([]);
      setFlat([]);
      setError(null);
      // Stay in the loading state until identity resolution finishes so the
      // shell never flashes "no menu" on boot.
      setLoading(identityLoading);
      return;
    }
    // Paint the previous session's menu tree immediately, then refresh.
    setTree(readCachedMenuTree(browserMenuStorage(), userId, tenantId, productId) ?? []);
    setError(null);
    void reload();
  }, [userId, tenantId, productId, identityLoading, reload]);

  useEffect(() => {
    setFlat(flattenMenus(tree, { locale, isKnown }));
  }, [tree, locale]);

  useEffect(() => {
    if (!userId) return;
    let cancelled = false;
    client
      .get<{
        data: { apps: Array<{ app_key: string; title: string; title_i18n?: Record<string, string> }> };
      }>("/admin/app-catalog")
      .then((body) => {
        if (cancelled) return;
        const titles: Record<string, string> = {};
        for (const app of body.data?.apps ?? []) {
          titles[app.app_key] =
            app.title_i18n?.["zh-CN"] ?? app.title_i18n?.["en-US"] ?? app.title;
        }
        setAppTitles(titles);
      })
      .catch(() => undefined);
    return () => {
      cancelled = true;
    };
  }, [userId]);

  const badgeOf = useCallback(
    (node: MenuNode) => {
      if (node.component_key !== "ops.messaging.inbox" || unreadCount <= 0) {
        return null;
      }
      return {
        badgeDot: true,
        badgeText: unreadCount > 99 ? "99+" : String(unreadCount),
      };
    },
    [unreadCount],
  );

  const appTitleOf = useCallback(
    (appKey: string) => appTitles[appKey] ?? appKey,
    [appTitles],
  );

  const nav = useMemo(
    () => toNavTree(tree, locale, { isKnown, badgeOf, groupApps, appTitleOf }),
    [tree, locale, badgeOf, groupApps, appTitleOf],
  );

  const value = useMemo(
    () => ({ tree, nav, flat, loading, error, reload, unreadCount }),
    [tree, nav, flat, loading, error, reload, unreadCount],
  );

  return <Ctx.Provider value={value}>{children}</Ctx.Provider>;
}

export function useMenus() {
  return useContext(Ctx);
}
