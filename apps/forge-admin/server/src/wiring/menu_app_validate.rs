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

/// ADR-030 R8: Hosted owner's resolved app_key must be a declared host.
/// Top-level Hosted menus are allowed.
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
        let allowed = hosted_allowed
            .entry(seed.owner_id.clone())
            .or_insert_with(|| allowed_host_app_keys(&desc));
        if allowed.is_empty() {
            return Err(format!(
                "hosted module `{}` declares no resolvable host app_key (menu `{}`)",
                seed.owner_id, seed.id
            ));
        }
        let resolved = app_key_for_owner(&seed.owner_id, &mut describe)?;
        let Some(app_key) = resolved else {
            return Err(format!(
                "hosted menu `{}` (owner `{}`) resolves to no application",
                seed.id, seed.owner_id
            ));
        };
        if !allowed.contains(&app_key) {
            return Err(format!(
                "hosted menu `{}` (owner `{}`) resolves to `{app_key}`; allowed host app keys: {:?}",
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
    app_key_for_owner(&seed.owner_id, describe)
}

/// Every child seed must resolve to the same application as its parent.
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
        let child_key = seed_app_key(seed, &mut describe)?.ok_or_else(|| {
            format!(
                "menu `{}` owner `{}` resolves to no application",
                seed.id, seed.owner_id
            )
        })?;
        let parent_key = seed_app_key(parent, &mut describe)?.ok_or_else(|| {
            format!(
                "menu `{}` parent `{}` owner `{}` resolves to no application",
                seed.id, parent.id, parent.owner_id
            )
        })?;
        if child_key != parent_key {
            return Err(format!(
                "menu `{}` app `{child_key}` disagrees with parent `{}` app `{parent_key}`",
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
