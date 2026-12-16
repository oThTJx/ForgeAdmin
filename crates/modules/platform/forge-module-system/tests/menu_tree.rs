use forge_module_system::menu_tree::authorized_menu_tree;
use forge_module_system::MenuRecord;
use std::collections::BTreeSet;

fn menu(id: &str, kind: &str, path: Option<&str>) -> MenuRecord {
    MenuRecord {
        id: id.into(),
        title: id.into(),
        menu_type: kind.into(),
        path: path.map(str::to_string),
        component_key: if kind == "menu" {
            Some(id.into())
        } else {
            None
        },
        ..MenuRecord::default()
    }
}

#[test]
fn missing_ancestor_drops_candidate() {
    let mut orphan = menu("orphan", "menu", Some("/orphan"));
    orphan.parent_id = Some("missing".into());

    let tree = authorized_menu_tree(&["*".into()], &BTreeSet::new(), true, vec![orphan]);
    assert!(tree.is_empty());
}

#[test]
fn non_directory_ancestor_drops_candidate() {
    let leaf_parent = menu("leaf", "menu", Some("/leaf"));
    let mut child = menu("child", "menu", Some("/child"));
    child.parent_id = Some("leaf".into());

    let tree = authorized_menu_tree(
        &["*".into()],
        &BTreeSet::new(),
        true,
        vec![leaf_parent, child],
    );
    assert_eq!(tree.len(), 1);
    assert_eq!(tree[0].menu.id, "leaf");
}

#[test]
fn authorization_intersects_permissions_and_role_menu_ids() {
    let a = MenuRecord {
        permission: Some("a.access".into()),
        ..menu("a", "menu", Some("/a"))
    };
    let b = MenuRecord {
        permission: Some("b.access".into()),
        ..menu("b", "menu", Some("/b"))
    };
    let mut granted = BTreeSet::new();
    granted.insert("a".into());

    let none = authorized_menu_tree(
        &["a.access".into()],
        &BTreeSet::new(),
        false,
        vec![a.clone(), b.clone()],
    );
    assert!(none.is_empty());

    let no_perm = authorized_menu_tree(
        &["other.access".into()],
        &granted,
        false,
        vec![a.clone(), b.clone()],
    );
    assert!(no_perm.is_empty());

    let ok = authorized_menu_tree(
        &["a.access".into()],
        &granted,
        false,
        vec![a.clone(), b.clone()],
    );
    assert_eq!(ok.len(), 1);
    assert_eq!(ok[0].menu.id, "a");

    let wild = authorized_menu_tree(&["*".into()], &BTreeSet::new(), true, vec![a, b]);
    assert_eq!(wild.len(), 2);
}

#[test]
fn hidden_enabled_menu_is_returned_but_disabled_is_not() {
    let hidden = MenuRecord {
        visible: false,
        ..menu("h", "menu", Some("/h"))
    };
    let disabled = MenuRecord {
        enabled: false,
        ..menu("d", "menu", Some("/d"))
    };
    let tree = authorized_menu_tree(
        &["*".into()],
        &BTreeSet::new(),
        true,
        vec![hidden, disabled],
    );
    assert_eq!(tree.len(), 1);
    assert_eq!(tree[0].menu.id, "h");
    assert!(!tree[0].menu.visible);
}

#[test]
fn cyclic_data_is_fail_closed() {
    let mut a = menu("a", "dir", None);
    let mut b = menu("b", "dir", None);
    a.parent_id = Some("b".into());
    b.parent_id = Some("a".into());
    let tree = authorized_menu_tree(&["*".into()], &BTreeSet::new(), true, vec![a, b]);
    assert!(tree.is_empty());
}

#[test]
fn buttons_under_directory_are_excluded_from_navigation() {
    let dir = menu("d", "dir", None);
    let button = MenuRecord {
        parent_id: Some("d".into()),
        permission: Some("d.create".into()),
        visible: false,
        ..menu("d.create", "button", None)
    };
    let mut granted = BTreeSet::new();
    granted.insert("d".into());
    granted.insert("d.create".into());
    let tree = authorized_menu_tree(&[], &granted, false, vec![dir.clone(), button.clone()]);
    assert_eq!(tree.len(), 1);
    assert_eq!(tree[0].menu.id, "d");
    assert!(tree[0].children.is_empty());

    // wildcard must not leak buttons into navigation either
    let wild = authorized_menu_tree(&["*".into()], &BTreeSet::new(), true, vec![dir, button]);
    assert_eq!(wild.len(), 1);
    assert!(wild[0].children.is_empty());
}

#[test]
fn granted_child_pulls_ancestor_directory_without_menu_ids() {
    let dir = menu("d", "dir", None);
    let child = MenuRecord {
        parent_id: Some("d".into()),
        permission: Some("c.access".into()),
        ..menu("c", "menu", Some("/c"))
    };
    let mut granted = BTreeSet::new();
    granted.insert("c".into());
    let tree = authorized_menu_tree(&["c.access".into()], &granted, false, vec![dir, child]);
    assert_eq!(tree.len(), 1);
    assert_eq!(tree[0].menu.id, "d");
    assert_eq!(tree[0].children.len(), 1);
    assert_eq!(tree[0].children[0].menu.id, "c");
}
