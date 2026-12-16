/**
 * Pure helpers behind the product editor's governance warning and its
 * cascade confirmation.
 *
 * A product's menu ceiling is derived from its applications (all menus) or
 * from the checked menus (explicit mode). A ceiling without the user / role
 * management menus leaves tenant operators with no self-service entry, so the
 * editor warns before saving — a warning, never a hard block (spec L61).
 *
 * The text helpers take an optional translator so the page can localize them
 * with its own `t("products.*")` keys; without one they fall back to the
 * Chinese default text.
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

function interpolate(template: string, params: Record<string, string | number>): string {
  return template.replace(/\{\{(\w+)\}\}/g, (match, name) =>
    name in params ? String(params[name]) : match,
  );
}

/** Default translator: renders the caller's `defaultValue` template. */
const fallbackTranslator: EditorTranslator = (_key, params) =>
  interpolate(String(params.defaultValue ?? ""), params);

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

/** Warning text for a ceiling that omits governance menus, `null` otherwise. */
export function editorWarning(
  missing: string[],
  t: EditorTranslator = fallbackTranslator,
): string | null {
  if (missing.length === 0) return null;
  return t("products.governanceWarning", {
    menus: missing.join(", "),
    defaultValue:
      "当前菜单范围缺少 {{menus}}：面向租户的产品建议包含用户/角色管理，否则租户没有自助入口。",
  });
}

export type ProductUsage = { tenant_count?: number; role_count?: number };

/**
 * The warning the editor shows for its current selection (nothing when no
 * application is selected yet, or when the ceiling keeps both governance
 * menus). Cheap enough to compute during render: it is one pass over the
 * selected applications' menus.
 */
export function governanceWarning(
  mode: "all" | "explicit",
  apps: EditorMenuSource[],
  selectedApps: string[],
  menuByApp: Record<string, string[]>,
  t?: EditorTranslator,
): string | null {
  if (selectedApps.length === 0) return null;
  const ids = effectiveMenuIds(mode, apps, selectedApps, menuByApp);
  return editorWarning(missingGovernanceMenus(ids), t);
}

/**
 * Cascade confirmation text for an edit save. There is no session registry to
 * count, so the dialog states the tenants and roles it will rewrite and says
 * that affected sessions refresh under the new grants (no invented counts).
 */
export function cascadeConfirmText(
  usage: ProductUsage,
  t: EditorTranslator = fallbackTranslator,
): string {
  return t("products.cascadeConfirm", {
    tenants: usage.tenant_count ?? 0,
    roles: usage.role_count ?? 0,
    defaultValue:
      "保存后将按新的菜单范围重算 {{tenants}} 个租户与 {{roles}} 个角色（含系统角色）的授权，受影响的会话将按新权限刷新。",
  });
}
