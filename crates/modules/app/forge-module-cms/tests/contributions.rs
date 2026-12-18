//! Minimal contract for the CMS module surface: permissions must be carried by
//! menu nodes, and content inputs must be validated (STANDARDS §2.6/§2.7).

use std::collections::BTreeSet;

use forge_module_cms::{
    contributed_menu_seeds, contributed_permission_codes, validate_kind, validate_slug,
    validate_status, CMS_PERMISSION_CODES, COMPONENT_KEY, MODULE_ID,
};

#[test]
fn every_permission_is_carried_by_a_menu_node() {
    let seeds = contributed_menu_seeds();
    assert!(!seeds.is_empty(), "cms must contribute menus");
    for seed in &seeds {
        assert_eq!(seed.owner_id, MODULE_ID, "{}: owner", seed.id);
        assert!(!seed.title_i18n.is_empty(), "{}: title_i18n", seed.id);
    }

    let carried: BTreeSet<&str> = seeds
        .iter()
        .filter_map(|s| s.permission.as_deref())
        .collect();
    let codes = contributed_permission_codes();
    assert_eq!(
        codes,
        CMS_PERMISSION_CODES
            .iter()
            .map(|c| c.to_string())
            .collect::<Vec<_>>()
    );
    for code in CMS_PERMISSION_CODES {
        assert!(
            carried.contains(code),
            "{code} is not carried by any menu node"
        );
    }

    let page = seeds
        .iter()
        .find(|s| s.menu_type == "menu")
        .expect("cms page menu");
    assert_eq!(page.component_key.as_deref(), Some(COMPONENT_KEY));
}

#[test]
fn content_inputs_are_normalized_and_rejected() {
    assert_eq!(validate_kind(" Page ").unwrap(), "page");
    assert_eq!(validate_kind("banner").unwrap(), "banner");
    assert!(validate_kind("product").is_err());

    assert_eq!(validate_status(" Published ").unwrap(), "published");
    assert!(validate_status("live").is_err());

    assert_eq!(validate_slug(" About-Us_2 ").unwrap(), "about-us_2");
    assert!(validate_slug("").is_err());
    assert!(validate_slug("bad slug!").is_err());
    assert!(validate_slug(&"a".repeat(65)).is_err());
}
