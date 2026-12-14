//! Dict/param validation + config_revision cache invalidation (Task 12).

use forge_module_system::{
    validate_dict_item, validate_dict_type, validate_param, DictItemRecord,
    DictTypeRecord, MemoryCatalog, ParamRecord,
};

#[tokio::test]
async fn param_save_rejects_invalid_key_and_bumps_revision() {
    let catalog = MemoryCatalog::new();
    assert_eq!(catalog.config_revision(), 0);

    let bad = ParamRecord {
        id: "p0".into(),
        key: "".into(),
        value: "x".into(),
        remark: None,
    };
    assert!(validate_param(&bad).is_err());

    let ok = ParamRecord {
        id: "p1".into(),
        key: "site.title".into(),
        value: "Forge".into(),
        remark: None,
    };
    validate_param(&ok).unwrap();
    catalog.save_param(ok.clone()).await.unwrap();
    assert_eq!(catalog.config_revision(), 1);

    let rows = catalog.list_params().await.unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].key, "site.title");

    catalog.delete_param("p1".into()).await.unwrap();
    assert_eq!(catalog.config_revision(), 2);
    assert!(catalog.list_params().await.unwrap().is_empty());
}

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
