//! Application menu roots + ADR-030 R8 hosted-module mount checks (W1c).

use forge_admin_runtime::MenuSeed;
use forge_kernel::module::{ModuleDescriptor, ModuleKind};
use std::collections::{HashMap, HashSet};

const APP_KEY_PREFIX: &str = "forge.app.";
const MODULE_PREFIX: &str = "forge.module.";
const PLATFORM_MODULE: &str = "forge.module.system";
const PLATFORM_APP_KEY: &str = "forge.app.platform";

/// Derive `app_key` from a module id (`forge.module.mall` → `forge.app.mall`).
/// Platform is fixed to `forge.app.platform` (not `forge.app.system`).
pub fn app_key_for_module(module_id: &str) -> Option<String> {
    if module_id == PLATFORM_MODULE {
        return Some(PLATFORM_APP_KEY.into());
    }
    module_id
        .strip_prefix(MODULE_PREFIX)
        .filter(|name| !name.is_empty() && !name.contains('.'))
        .map(|name| format!("{APP_KEY_PREFIX}{name}"))
}

fn is_app_root_id(id: &str) -> bool {
    id.starts_with(APP_KEY_PREFIX)
        && id.len() > APP_KEY_PREFIX.len()
        && !id[APP_KEY_PREFIX.len()..].contains('.')
}

/// Every top-level seed must be an application root (`forge.app.*`).
/// Legacy `business` and any other non-app root fail closed.
pub fn validate_app_menu_roots(seeds: &[MenuSeed]) -> Result<(), String> {
    for seed in seeds {
        if seed.parent_id.is_some() {
            continue;
        }
        if seed.id == "business" {
            return Err("menu root `business` is retired; use forge.app.* roots".into());
        }
        if !is_app_root_id(&seed.id) {
            return Err(format!(
                "menu root `{}` must be an application key (`forge.app.*`)",
                seed.id
            ));
        }
        if seed.menu_type != "dir" {
            return Err(format!(
                "application root `{}` must be menu_type=dir (got {})",
                seed.id, seed.menu_type
            ));
        }
    }
    Ok(())
}

fn walk_to_root<'a>(
    by_id: &HashMap<&'a str, &'a MenuSeed>,
    start: &'a str,
) -> Result<&'a str, String> {
    let mut cur = start;
    let mut seen = HashSet::new();
    loop {
        if !seen.insert(cur) {
            return Err(format!("menu parent cycle involving `{cur}`"));
        }
        let Some(seed) = by_id.get(cur) else {
            return Err(format!("menu `{start}` parent chain missing `{cur}`"));
        };
        match seed.parent_id.as_deref() {
            None => return Ok(seed.id.as_str()),
            Some(parent) => cur = parent,
        }
    }
}

/// ADR-030 R8: every Hosted-owned seed must hang under a declared host app root.
pub fn validate_hosted_menu_mounts<F>(seeds: &[MenuSeed], mut describe: F) -> Result<(), String>
where
    F: FnMut(&str) -> Option<ModuleDescriptor>,
{
    let by_id: HashMap<&str, &MenuSeed> = seeds.iter().map(|s| (s.id.as_str(), s)).collect();
    let mut hosted_allowed: HashMap<String, HashSet<String>> = HashMap::new();

    for seed in seeds {
        let Some(desc) = describe(&seed.owner_id) else {
            // Host-owned seeds (`forge.host.*`) skip R8; unknown modules fail closed.
            if seed.owner_id.starts_with("forge.host.") {
                continue;
            }
            return Err(format!(
                "menu `{}` owner `{}` has no ModuleDescriptor",
                seed.id, seed.owner_id
            ));
        };
        if desc.module_kind != ModuleKind::Hosted {
            continue;
        }
        let allowed = hosted_allowed
            .entry(seed.owner_id.clone())
            .or_insert_with(|| {
                desc.hosts
                    .iter()
                    .filter_map(|host| app_key_for_module(host.as_str()))
                    .collect()
            });
        if allowed.is_empty() {
            return Err(format!(
                "hosted module `{}` declares no resolvable host app_key (menu `{}`)",
                seed.owner_id, seed.id
            ));
        }
        let root = walk_to_root(&by_id, seed.id.as_str())?;
        if seed.parent_id.is_none() {
            return Err(format!(
                "hosted menu `{}` (owner `{}`) must not be a root; mount under {:?}",
                seed.id, seed.owner_id, allowed
            ));
        }
        if !allowed.contains(root) {
            return Err(format!(
                "hosted menu `{}` (owner `{}`) roots at `{root}`; allowed host app keys: {:?}",
                seed.id, seed.owner_id, allowed
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_admin_runtime::i18n_map;
    use forge_kernel::module::ModuleDescriptor;

    fn seed(id: &str, parent: Option<&str>, owner: &str) -> MenuSeed {
        MenuSeed {
            id: id.into(),
            parent_id: parent.map(str::to_string),
            title: id.into(),
            title_i18n: i18n_map(id, id),
            menu_type: "dir".into(),
            sort: 1,
            owner_id: owner.into(),
            icon: Some("ri:apps-line".into()),
            ..MenuSeed::default()
        }
    }

    #[test]
    fn app_key_platform_and_apps() {
        assert_eq!(
            app_key_for_module("forge.module.system").as_deref(),
            Some("forge.app.platform")
        );
        assert_eq!(
            app_key_for_module("forge.module.mall").as_deref(),
            Some("forge.app.mall")
        );
        assert!(app_key_for_module("forge.host.mcp").is_none());
    }

    #[test]
    fn roots_must_be_forge_app() {
        let ok = vec![seed("forge.app.mall", None, "forge.module.mall")];
        assert!(validate_app_menu_roots(&ok).is_ok());
        let bad = vec![seed("business", None, "forge.module.system")];
        assert!(validate_app_menu_roots(&bad)
            .unwrap_err()
            .contains("business"));
        let orphan = vec![seed("dashboard", None, "forge.module.system")];
        assert!(validate_app_menu_roots(&orphan)
            .unwrap_err()
            .contains("forge.app.*"));
    }

    #[test]
    fn hosted_must_mount_under_host_app() {
        let describe = |id: &str| match id {
            "forge.module.mall" => {
                Some(ModuleDescriptor::new("forge.module.mall").module_kind(ModuleKind::App))
            }
            "forge.module.distribution" => Some(
                ModuleDescriptor::new("forge.module.distribution")
                    .module_kind(ModuleKind::Hosted)
                    .hosted_by(["forge.module.mall"]),
            ),
            "forge.module.cms" => {
                Some(ModuleDescriptor::new("forge.module.cms").module_kind(ModuleKind::App))
            }
            _ => None,
        };
        let ok = vec![
            seed("forge.app.mall", None, "forge.module.mall"),
            seed(
                "biz.distribution",
                Some("forge.app.mall"),
                "forge.module.distribution",
            ),
        ];
        assert!(validate_hosted_menu_mounts(&ok, describe).is_ok());

        let root_hosted = vec![seed("biz.distribution", None, "forge.module.distribution")];
        assert!(validate_hosted_menu_mounts(&root_hosted, describe)
            .unwrap_err()
            .contains("must not be a root"));

        let wrong_host = vec![
            seed("forge.app.cms", None, "forge.module.cms"),
            seed(
                "biz.distribution",
                Some("forge.app.cms"),
                "forge.module.distribution",
            ),
        ];
        assert!(validate_hosted_menu_mounts(&wrong_host, describe)
            .unwrap_err()
            .contains("allowed host"));
    }
}
