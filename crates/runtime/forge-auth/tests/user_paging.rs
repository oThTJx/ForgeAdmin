//! Default UserDirectory::list_page slices + searches the memory directory.

use forge_auth::{MemoryUserDirectory, UserAccount, UserDirectory, UserStatus};
use forge_kernel::core::AttrMap;

fn user(id: &str, name: &str) -> UserAccount {
    UserAccount {
        id: id.into(),
        username: name.into(),
        password: "x".into(),
        status: UserStatus::Active,
        permissions: vec![],
        perm_version: 1,
        deleted: false,
        attrs: AttrMap::new(),
        allowed_entries: vec![],
        locale: "zh-CN".into(),
        is_platform_admin: false,
    }
}

#[tokio::test]
async fn memory_list_page_slices_and_searches() {
    let dir = MemoryUserDirectory::new();
    for (id, name) in [("1", "alice"), ("2", "bob"), ("3", "alicia")] {
        dir.save(user(id, name)).await.expect("save");
    }

    let (items, total) = dir.list_page(Some("ali".into()), 0, 1).await.expect("page");
    assert_eq!(total, 2);
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].username, "alice");

    // Sorted asc: alice, alicia, bob   offset 1 is "alicia".
    let (page2, total2) = dir.list_page(None, 1, 1).await.expect("page2");
    assert_eq!(total2, 3);
    assert_eq!(page2[0].username, "alicia");
}

#[tokio::test]
async fn locale_defaults_to_zh() {
    let dir = MemoryUserDirectory::new();
    dir.save(user("1", "alice")).await.expect("save");
    assert_eq!(dir.find_by_id("1").await.unwrap().unwrap().locale, "zh-CN");
}
