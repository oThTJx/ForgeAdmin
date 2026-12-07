import type { MouseEvent } from "react";

/**
 * Shared ProTable toolbar chrome for every admin list.
 *
 * Layout contract:
 *   LEFT  (`toolbar.title`)     — data ops: create / import / export / recycle / batch
 *   RIGHT (`toolBarRender`)     — view chrome: columns / saved views (ListViewBar)
 *   RIGHT (`options` icons)     — reload · density · fullScreen
 *
 * Do not put data-ops in `toolBarRender` (they would sit next to option icons).
 * Do not enable `options.setting` when ListViewBar already owns column visibility.
 *
 * Controlled `dataSource` lists must pass `reload: () => pageReload()` —
 * ProTable's built-in reload only works with `request`.
 */
export type ProTableReloadOption =
  | boolean
  | ((e: MouseEvent<HTMLSpanElement>, action?: unknown) => void);

export function defaultProTableOptions(overrides?: {
  density?: boolean;
  fullScreen?: boolean;
  reload?: ProTableReloadOption;
  setting?: boolean;
}): {
  density: boolean;
  fullScreen: boolean;
  reload: ProTableReloadOption;
  setting: boolean;
} {
  return {
    density: overrides?.density ?? true,
    fullScreen: overrides?.fullScreen ?? true,
    reload: overrides?.reload ?? true,
    setting: overrides?.setting ?? false,
  };
}

export type CrudErrorContext = {
  resourceKey: string;
  /** i18n lookup */
  t: (key: string) => string;
};

/**
 * Map API errors to user-facing copy.
 * Optimistic-lock `conflict` is distinct from business uniqueness conflicts.
 */
export function mapCrudWriteError(
  error: unknown,
  ctx: CrudErrorContext,
): { message: string; isOptimisticLock: boolean; isUsernameTaken: boolean } {
  const code = (error as { code?: string }).code;
  const raw = (error as Error).message || "";
  const lower = raw.toLowerCase();
  const isOptimisticLock = code === "conflict";
  const isUsernameTaken =
    ctx.resourceKey === "system.users" &&
    (lower.includes("username") ||
      lower.includes("already") ||
      lower.includes("exists") ||
      lower.includes("占用") ||
      lower.includes("已存在"));

  if (isOptimisticLock && !isUsernameTaken) {
    return {
      message: ctx.t("errors.conflict"),
      isOptimisticLock: true,
      isUsernameTaken: false,
    };
  }
  if (isUsernameTaken) {
    return {
      message: ctx.t("users.usernameExists"),
      isOptimisticLock: false,
      isUsernameTaken: true,
    };
  }
  return {
    message: raw || ctx.t("errors.generic"),
    isOptimisticLock: false,
    isUsernameTaken: false,
  };
}
