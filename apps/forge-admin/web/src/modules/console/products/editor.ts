/**
 * Pure helpers behind the product editor's governance warning and its
 * cascade confirmation.
 *
 * A product's menu ceiling is derived from its applications (all menus) or
 * from the checked menus (explicit mode). A ceiling without the user / role
 * management menus leaves tenant operators with no self-service entry, so the
 * editor warns before saving — a warning, never a hard block (spec L61).
 *
 * The text helpers require a translator: the locale dictionaries own the only
 * copy of the user-facing strings, so nothing here embeds a second one. Menu
 * titles come from the caller as well (the loaded options know them), because
 * the ids alone are not what an operator should read.
 */

export type EditorMenuSource = {
  app_key: string;
  menus: { id: string }[];
};

/** Menus that make a product self-serviceable by a tenant operator. */
export const GOVERNANCE_MENU_IDS = ["system.users", "system.roles"] as const;

export type EditorTranslator = (
  key: string,
  params: Record<string, string | number>,
) => string;

/** Menu id → title from the loaded options (undefined when the id is unknown). */
export type MenuTitleResolver = (id: string) => string | undefined;

/**
 * The menu ids the editor would actually save: every menu of the selected
 * applications in `all` mode, only the checked ids in `explicit` mode.
 */
export function effectiveMenuIds(
  mode: "all" | "explicit",
  apps: EditorMenuSource[],
  selectedApps: string[],
  menuByApp: Record<string, string[]>,
): string[] {
  const ids: string[] = [];
  for (const appKey of selectedApps) {
    if (mode === "explicit") {
      ids.push(...(menuByApp[appKey] ?? []));
      continue;
    }
    const app = apps.find((item) => item.app_key === appKey);
    ids.push(...(app?.menus ?? []).map((menu) => menu.id));
  }
  return ids;
}

/** Which governance menus the ceiling omits (empty when both are present). */
export function missingGovernanceMenus(ids: Iterable<string>): string[] {
  const present = new Set(ids);
  return GOVERNANCE_MENU_IDS.filter((id) => !present.has(id));
}

/**
 * Warning text for a ceiling that omits governance menus, `null` otherwise.
 * The menus are named by title; only an id the options do not know stays an id.
 */
export function editorWarning(
  missing: string[],
  t: EditorTranslator,
  menuTitle?: MenuTitleResolver,
): string | null {
  if (missing.length === 0) return null;
  return t("products.governanceWarning", {
    menus: missing.map((id) => menuTitle?.(id) ?? id).join(", "),
  });
}

export type ProductUsage = { tenant_count?: number; role_count?: number };

/**
 * The warning the editor shows for its current selection (nothing when no
 * application is selected yet, or when the ceiling keeps both governance
 * menus). Cheap enough to compute during render: it is one pass over the
 * selected applications' menus.
 *
 * Unknown is not missing: a selected key the loaded options do not carry
 * (options still in flight, or an application this deployment no longer
 * ships) has an unknown menu set, so the helper stays silent instead of
 * claiming the ceiling drops governance menus it cannot see.
 */
export function governanceWarning(
  mode: "all" | "explicit",
  apps: EditorMenuSource[],
  selectedApps: string[],
  menuByApp: Record<string, string[]>,
  t: EditorTranslator,
  menuTitle?: MenuTitleResolver,
): string | null {
  if (selectedApps.length === 0) return null;
  const known = new Set(apps.map((app) => app.app_key));
  if (selectedApps.some((appKey) => !known.has(appKey))) return null;
  const ids = effectiveMenuIds(mode, apps, selectedApps, menuByApp);
  return editorWarning(missingGovernanceMenus(ids), t, menuTitle);
}

/**
 * Cascade confirmation text for an edit save. There is no session registry to
 * count, so the dialog states the tenants and roles it will rewrite and says
 * that affected sessions refresh under the new grants (no invented counts).
 */
export function cascadeConfirmText(usage: ProductUsage, t: EditorTranslator): string {
  return t("products.cascadeConfirm", {
    tenants: usage.tenant_count ?? 0,
    roles: usage.role_count ?? 0,
  });
}
