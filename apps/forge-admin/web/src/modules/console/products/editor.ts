/**
 * Pure helpers for the product editor: capability ceiling selection and
 * cascade confirmation. Base menus are always in the product-shell ceiling
 * (`expand(base)`), so they are never submitted and never drive governance
 * warnings. Capability pages come from selected apps + selected Hosted
 * features; only checked capability page ids are saved.
 */

export type EditorMenu = {
  id: string;
  title?: string;
  parent_id?: string | null;
  menu_type?: string;
  app_key?: string | null;
  owner_id?: string | null;
};

export type EditorAppSource = {
  app_key: string;
  title?: string;
  menus: EditorMenu[];
};

export type EditorHostedFeature = {
  id: string;
  title?: string;
  host_apps: string[];
  menus: EditorMenu[];
};

export type EditorTranslator = (
  key: string,
  params: Record<string, string | number>,
) => string;

/**
 * Capability menus available for the current app + Hosted selection.
 * Hosted menus are included only when at least one of their host apps is
 * selected (or the feature lists no host constraint).
 */
export function availableCapabilityMenus(
  apps: EditorAppSource[],
  selectedApps: string[],
  hosted: EditorHostedFeature[],
  selectedFeatures: string[],
): EditorMenu[] {
  const selected = new Set(selectedApps);
  const out: EditorMenu[] = [];
  const seen = new Set<string>();
  for (const appKey of selectedApps) {
    const app = apps.find((item) => item.app_key === appKey);
    for (const menu of app?.menus ?? []) {
      if (seen.has(menu.id)) continue;
      seen.add(menu.id);
      out.push(menu);
    }
  }
  for (const featureId of selectedFeatures) {
    const feature = hosted.find((item) => item.id === featureId);
    if (!feature) continue;
    if (
      feature.host_apps.length > 0 &&
      !feature.host_apps.some((host) => selected.has(host))
    ) {
      continue;
    }
    for (const menu of feature.menus) {
      if (seen.has(menu.id)) continue;
      seen.add(menu.id);
      out.push(menu);
    }
  }
  return out;
}

/** Default-check every available capability page when Hosted/apps change. */
export function defaultCapabilitySelection(menus: EditorMenu[]): string[] {
  return menus
    .filter((menu) => menu.menu_type !== "dir")
    .map((menu) => menu.id);
}

/**
 * Keep checked ids that remain available; when a source newly appears, add its
 * default page ids so Hosted injection stays checked-by-default.
 */
export function mergeCapabilitySelection(
  previous: string[],
  available: EditorMenu[],
  newlyAdded: EditorMenu[],
): string[] {
  const availableIds = new Set(available.map((menu) => menu.id));
  const kept = previous.filter((id) => availableIds.has(id));
  const keptSet = new Set(kept);
  for (const id of defaultCapabilitySelection(newlyAdded)) {
    if (availableIds.has(id) && !keptSet.has(id)) {
      kept.push(id);
      keptSet.add(id);
    }
  }
  return kept;
}

export type ProductUsage = { tenant_count?: number; role_count?: number };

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
