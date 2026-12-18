//! Menu surface contract: explicit on writes, fail-closed to `control` on reads.

use forge_admin_runtime::MenuSeed;
use forge_module_system::{MenuRecord, MenuSurface, MenuWrite};

#[test]
fn surface_round_trips_through_strings() {
    for (surface, raw) in [
        (MenuSurface::Control, "control"),
        (MenuSurface::Base, "base"),
        (MenuSurface::Capability, "capability"),
    ] {
        assert_eq!(surface.as_str(), raw);
        assert_eq!(surface.to_string(), raw);
        assert_eq!(MenuSurface::parse(raw), Some(surface));
        assert_eq!(MenuSurface::parse_or_control(raw), surface);
    }
    assert_eq!(MenuSurface::parse("unknown"), None);
    assert_eq!(
        MenuSurface::parse_or_control("unknown"),
        MenuSurface::Control
    );
}

#[test]
fn menu_record_reads_fail_closed_to_control() {
    let missing: MenuRecord = serde_json::from_value(serde_json::json!({
        "id": "a",
        "title": "A",
        "menu_type": "menu"
    }))
    .unwrap();
    assert_eq!(missing.surface, MenuSurface::Control);

    let unknown: MenuRecord = serde_json::from_value(serde_json::json!({
        "id": "b",
        "title": "B",
        "menu_type": "menu",
        "surface": "not-a-surface"
    }))
    .unwrap();
    assert_eq!(unknown.surface, MenuSurface::Control);

    let base: MenuRecord = serde_json::from_value(serde_json::json!({
        "id": "c",
        "title": "C",
        "menu_type": "menu",
        "surface": "base"
    }))
    .unwrap();
    assert_eq!(base.surface, MenuSurface::Base);
}

#[test]
fn menu_write_requires_explicit_valid_surface() {
    let missing: MenuWrite = serde_json::from_value(serde_json::json!({
        "title": "A",
        "menu_type": "menu"
    }))
    .unwrap();
    assert_eq!(missing.require_surface(), Err("menu.surface.required"));

    let unknown: MenuWrite = serde_json::from_value(serde_json::json!({
        "title": "A",
        "menu_type": "menu",
        "surface": "foo"
    }))
    .unwrap();
    assert_eq!(unknown.require_surface(), Err("menu.surface.invalid"));

    let valid: MenuWrite = serde_json::from_value(serde_json::json!({
        "title": "A",
        "menu_type": "menu",
        "surface": "base"
    }))
    .unwrap();
    assert_eq!(valid.require_surface(), Ok(MenuSurface::Base));
    assert_eq!(
        valid.into_record("a".into(), None, true).surface,
        MenuSurface::Base
    );
}

#[test]
fn seed_and_record_serialize_surface_consistently() {
    let seed = MenuSeed {
        id: "system.users".into(),
        title: "Users".into(),
        owner_id: "forge.module.system".into(),
        surface: Some(MenuSurface::Base),
        ..MenuSeed::default()
    };
    let seed_json = serde_json::to_value(&seed).unwrap();
    assert_eq!(seed_json["surface"], "base");

    let record = MenuRecord {
        id: "system.users".into(),
        title: "Users".into(),
        owner_id: Some("forge.module.system".into()),
        surface: MenuSurface::Base,
        ..Default::default()
    };
    let record_json = serde_json::to_value(&record).unwrap();
    assert_eq!(record_json["surface"], "base");
    assert_eq!(seed_json["surface"], record_json["surface"]);
}
