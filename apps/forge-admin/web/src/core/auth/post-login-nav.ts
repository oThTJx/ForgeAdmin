export type PostLoginApp = { app_key?: string; home_path?: string | null };

export type PostLoginNavInput = {
  app_key?: string | null;
  app_selection_required?: boolean;
  applications?: PostLoginApp[];
};

/** True only when the server explicitly requires an application picker. */
export function shouldSelectApp(res: PostLoginNavInput): boolean {
  return res.app_selection_required === true;
}

/**
 * Land on the bound application's home_path.
 *
 * Do not use `applications[0]` alone: catalog order follows surface sort, and
 * the platform application is often listed after business apps.
 */
export function postLoginPath(res: PostLoginNavInput): string {
  const apps = res.applications ?? [];
  const bound = res.app_key
    ? apps.find((app) => app.app_key === res.app_key)
    : undefined;
  return bound?.home_path || apps[0]?.home_path || "/dashboard";
}
