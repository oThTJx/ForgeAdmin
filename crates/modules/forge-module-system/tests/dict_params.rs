//! Dict validation + config_revision cache invalidation.

use forge_module_system::{
    validate_dict_item, validate_dict_type, DictItemRecord, DictTypeRecord, MemoryCatalog,
};

#[tokio::test]
async fn dict_mutations_validate_and_invalidate_cache() {
    let catalog = MemoryCatalog::new();
    let before = catalog.config_revision();

    let ty = DictTypeRecord {
        id: "t1".into(),
        code: "order_status".into(),
        name: "Order status".into(),
    };
    validate_dict_type(&ty).unwrap();
    catalog.save_dict_type(ty).await.unwrap();
    assert!(catalog.config_revision() > before);

    let item = DictItemRecord {
        id: "i1".into(),
        type_code: "order_status".into(),
        label: "Open".into(),
        label_i18n: Default::default(),
        value: "open".into(),
        sort: 1,
    };
    validate_dict_item(&item).unwrap();
    let mid = catalog.config_revision();
    catalog.save_dict_item(item).await.unwrap();
    assert!(catalog.config_revision() > mid);

    let items = catalog
        .list_dict_items(Some("order_status".into()))
        .await
        .unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].value, "open");

    assert!(validate_dict_item(&DictItemRecord {
        id: String::new(),
        type_code: String::new(),
        label: "x".into(),
        label_i18n: Default::default(),
        value: "y".into(),
        sort: 0,
    })
    .is_err());
}

use forge_module_system::*;
