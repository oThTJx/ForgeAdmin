//! Flat-nav menu seed checks (ADR-030 R8 + app domain).

use forge_admin_runtime::MenuSeed;
use forge_kernel::module::{ModuleDescriptor, ModuleKind};
use forge_module_system::{app_key_for_module, app_key_for_owner, PLATFORM_APP_KEY};
use std::collections::{HashMap, HashSet};

const APP_KEY_PREFIX: &str = "forge.app.";

/// Reject retired `business` and any menu id in the `forge.app.*` key space.
pub fn validate_menu_seed_ids(seeds: &[MenuSeed]) -> Result<(), String> {
    for seed in seeds {
        if seed.id == "business" {
            return Err("menu id `business` is retired".into());
        }
        if seed.id.starts_with(APP_KEY_PREFIX) {
            return Err(format!(
                "menu id `{}` must not use the application key prefix (`forge.app.*`)",
                seed.id
            ));
        }
    }
    Ok(())
}

fn allowed_host_app_keys(desc: &ModuleDescriptor) -> HashSet<String> {
    desc.hosts
        .iter()
        .filter_map(|host| {
            if host.as_str() == "forge.module.system" {
                Some(PLATFORM_APP_KEY.to_string())
            } else {
                app_key_for_module(host.as_str())
            }
        })
        .collect()
}

/// ADR-030 R8 + surface rule: a Hosted menu is capability-owned (no single host
/// app key) and must belong to a Hosted module with 1..N declared hosts. Control
/// menus require the platform host; capability menus require any resolvable
/// host.
pub fn validate_hosted_menu_mounts<F>(seeds: &[MenuSeed], mut describe: F) -> Result<(), String>
where
    F: FnMut(&str) -> Option<ModuleDescriptor>,
{
    let mut hosted_allowed: HashMap<String, HashSet<String>> = HashMap::new();

    for seed in seeds {
        let Some(desc) = describe(&seed.owner_id) else {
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
        if !hosted_allowed.contains_key(&seed.owner_id) {
            let mut keys = HashSet::new();
            for host in &desc.hosts {
                let host_desc = describe(host.as_str()).ok_or_else(|| {
                    format!(
                        "hosted module `{}`: host `{host}` is not compiled (menu `{}`)",
                        seed.owner_id, seed.id
                    )
                })?;
                if !matches!(
                    host_desc.module_kind,
                    ModuleKind::App | ModuleKind::Platform
                ) {
                    return Err(format!(
                        "hosted module `{}`: host `{host}` must be App/Platform (menu `{}`)",
                        seed.owner_id, seed.id
                    ));
                }
                if let Some(key) = app_key_for_owner(host.as_str(), &mut describe)? {
                    keys.insert(key);
                }
            }
            hosted_allowed.insert(seed.owner_id.clone(), keys);
        }
        let allowed = hosted_allowed.get(&seed.owner_id).expect("inserted above");
        if allowed.is_empty() {
            return Err(format!(
                "hosted module `{}` declares no resolvable host app_key (menu `{}`)",
                seed.owner_id, seed.id
            ));
        }
        if seed.surface == Some(forge_admin_runtime::MenuSurface::Control)
            && !allowed.contains(PLATFORM_APP_KEY)
        {
            return Err(format!(
                "hosted control menu `{}` (owner `{}`) requires the platform host; allowed host app keys: {:?}",
                seed.id, seed.owner_id, allowed
            ));
        }
    }
    Ok(())
}

fn seed_app_key<F>(seed: &MenuSeed, describe: &mut F) -> Result<Option<String>, String>
where
    F: FnMut(&str) -> Option<ModuleDescriptor>,
{
    if let Some(desc) = describe(&seed.owner_id) {
        if desc.module_kind == ModuleKind::Hosted {
            return Ok(None);
        }
    }
    app_key_for_owner(&seed.owner_id, describe)
}

fn hosted_allows_app<F>(owner_id: &str, app_key: &str, describe: &mut F) -> bool
where
    F: FnMut(&str) -> Option<ModuleDescriptor>,
{
    match describe(owner_id) {
        Some(desc) if desc.module_kind == ModuleKind::Hosted => {
            allowed_host_app_keys(&desc).contains(app_key)
        }
        _ => false,
    }
}

/// Every child seed must resolve to the same application as its parent.
/// A Hosted menu (no single app key) may mount under one of its host apps.
pub fn validate_menu_app_domains<F>(seeds: &[MenuSeed], mut describe: F) -> Result<(), String>
where
    F: FnMut(&str) -> Option<ModuleDescriptor>,
{
    let by_id: HashMap<&str, &MenuSeed> = seeds.iter().map(|s| (s.id.as_str(), s)).collect();
    for seed in seeds {
        let Some(parent_id) = seed.parent_id.as_deref() else {
            continue;
        };
        let Some(parent) = by_id.get(parent_id) else {
            return Err(format!(
                "menu `{}` parent `{parent_id}` is missing from the seed set",
                seed.id
            ));
        };
        let child_key = seed_app_key(seed, &mut describe)?;
        let parent_key = seed_app_key(parent, &mut describe)?;
        let agrees = match (child_key.as_deref(), parent_key.as_deref()) {
            (Some(child), Some(parent)) => child == parent,
            (None, Some(parent_app)) => {
                hosted_allows_app(&seed.owner_id, parent_app, &mut describe)
            }
            (Some(child_app), None) => {
                hosted_allows_app(&parent.owner_id, child_app, &mut describe)
            }
            (None, None) => {
                seed.owner_id == parent.owner_id
                    || match (describe(&seed.owner_id), describe(&parent.owner_id)) {
                        (Some(child), Some(parent))
                            if child.module_kind == ModuleKind::Hosted
                                && parent.module_kind == ModuleKind::Hosted =>
                        {
                            let child_hosts = allowed_host_app_keys(&child);
                            let parent_hosts = allowed_host_app_keys(&parent);
                            child_hosts.iter().any(|app| parent_hosts.contains(app))
                        }
                        _ => false,
                    }
            }
        };
        if !agrees {
            let child_label = child_key.as_deref().unwrap_or("hosted");
            let parent_label = parent_key.as_deref().unwrap_or("hosted");
            return Err(format!(
                "menu `{}` app `{child_label}` disagrees with parent `{}` app `{parent_label}`",
                seed.id, parent.id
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

    fn describe(id: &str) -> Option<ModuleDescriptor> {
        match id {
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
            "forge.module.system" => {
                Some(ModuleDescriptor::new("forge.module.system").module_kind(ModuleKind::Platform))
            }
            _ => None,
        }
    }

    #[test]
    fn rejects_app_key_menu_ids_and_business() {
        let bad = vec![seed("forge.app.mall", None, "forge.module.mall")];
        assert!(validate_menu_seed_ids(&bad)
            .unwrap_err()
            .contains("forge.app."));
        let nested = vec![seed("forge.app.mall.tools", None, "forge.module.mall")];
        assert!(validate_menu_seed_ids(&nested)
            .unwrap_err()
            .contains("forge.app."));
        let business = vec![seed("business", None, "forge.module.system")];
        assert!(validate_menu_seed_ids(&business)
            .unwrap_err()
            .contains("business"));
        let ok = vec![seed("dashboard", None, "forge.module.system")];
        assert!(validate_menu_seed_ids(&ok).is_ok());
    }

    #[test]
    fn hosted_top_level_ok_when_host_matches() {
        let ok = vec![seed("biz.distribution", None, "forge.module.distribution")];
        assert!(validate_hosted_menu_mounts(&ok, describe).is_ok());
    }

    #[test]
    fn hosted_unresolvable_host_fails() {
        let describe_broken = |id: &str| match id {
            "forge.module.orphan" => Some(
                ModuleDescriptor::new("forge.module.orphan")
                    .module_kind(ModuleKind::Hosted)
                    .hosted_by(["forge.module.missing"]),
            ),
            _ => None,
        };
        let bad = vec![seed("x", None, "forge.module.orphan")];
        assert!(validate_hosted_menu_mounts(&bad, describe_broken).is_err());
    }

    #[test]
    fn domain_rejects_cross_app_parent() {
        let seeds = vec![
            seed("content.cms", None, "forge.module.cms"),
            seed(
                "biz.distribution",
                Some("content.cms"),
                "forge.module.distribution",
            ),
        ];
        let err = validate_menu_app_domains(&seeds, describe).unwrap_err();
        assert!(err.contains("disagrees"), "{err}");
    }

    #[test]
    fn domain_allows_same_app_nesting() {
        let seeds = vec![
            seed("biz.mall", None, "forge.module.mall"),
            seed(
                "biz.distribution",
                Some("biz.mall"),
                "forge.module.distribution",
            ),
        ];
        assert!(validate_menu_app_domains(&seeds, describe).is_ok());
    }
}
