//! Active menu owner ids for seed sync (modules + host feature owners).

use forge_admin_runtime::MenuSeed;
use forge_kernel::core::ModuleId;
use std::collections::BTreeSet;

/// Collect owner ids that may own menu rows under the current Profile/features.
///
/// - Every enabled Module id is active (even with zero menu seeds).
/// - Host feature menu owners (`forge.host.*`) come from the contributed seed list.
pub fn active_menu_owner_ids(module_ids: &[ModuleId], menus: &[MenuSeed]) -> Vec<String> {
    let mut owners: BTreeSet<String> = module_ids
        .iter()
        .map(|id| id.as_str().to_string())
        .collect();
    for seed in menus {
        if seed.owner_id.starts_with("forge.host.") {
            owners.insert(seed.owner_id.clone());
        }
    }
    owners.into_iter().collect()
}
