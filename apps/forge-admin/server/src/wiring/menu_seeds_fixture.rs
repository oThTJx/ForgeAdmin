//! Host-aligned menu seed fixture for contract tests (same feature gates as wiring).

use forge_admin_runtime::MenuSeed;

/// Menu seeds contributed by Modules + host feature appends for this binary.
///
/// Mirrors `host::build` aggregation: Module contributions (via public seed helpers)
/// then optional `forge.host.*` appends. Prefer this over a hand-built seed list.
pub fn active_menu_seed_fixture() -> Vec<MenuSeed> {
    let mut menus = Vec::new();
    menus.extend(forge_module_system::system_menu_seeds());
    menus.extend(forge_module_task::contributed_menu_seeds());
    menus.extend(forge_module_storage::contributed_menu_seeds());
    menus.extend(forge_module_messaging::contributed_menu_seeds());
    menus.extend(forge_module_integrations::contributed_menu_seeds());
    #[cfg(feature = "orders")]
    menus.extend(forge_module_orders::contributed_menu_seeds());
    #[cfg(feature = "crm")]
    menus.extend(forge_module_crm::contributed_menu_seeds());
    #[cfg(feature = "member")]
    menus.extend(forge_module_member::contributed_menu_seeds());
    #[cfg(feature = "module-distribution")]
    menus.extend(forge_module_distribution::contributed_menu_seeds());
    #[cfg(feature = "module-mall")]
    menus.extend(forge_module_mall::contributed_menu_seeds());
    #[cfg(feature = "module-affiliate")]
    menus.extend(forge_module_affiliate::contributed_menu_seeds());
    #[cfg(feature = "module-case-analysis")]
    menus.extend(forge_module_case_analysis::contributed_menu_seeds());
    #[cfg(feature = "module-ai")]
    menus.extend(forge_module_ai::contributed_menu_seeds());

    #[cfg(any(feature = "assistant", feature = "mcp-http", feature = "agent-run"))]
    {
        let mut permission_codes: Vec<String> = Vec::new();
        #[cfg(feature = "assistant")]
        crate::wiring::assistant_contrib::append(&mut menus, &mut permission_codes);
        #[cfg(feature = "assistant")]
        crate::wiring::kb_contrib::append(&mut menus, &mut permission_codes);
        #[cfg(feature = "mcp-http")]
        crate::wiring::mcp_contrib::append(&mut menus, &mut permission_codes);
        #[cfg(feature = "agent-run")]
        crate::wiring::runs_contrib::append(&mut menus, &mut permission_codes);
        let _ = permission_codes;
    }
    menus
}
