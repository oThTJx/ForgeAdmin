//! Typed validation for dictionary and parameter configuration surfaces.

use crate::catalog::{DictItemRecord, DictTypeRecord, ParamRecord};

/// Param keys: start with a letter, then letters/digits/`.`/`_`/`-`, length 1..=128.
pub fn validate_param(row: &ParamRecord) -> Result<(), String> {
    let key = row.key.trim();
    if key.is_empty() {
        return Err("key required".into());
    }
    if key.len() > 128 {
        return Err("key too long".into());
    }
    let mut chars = key.chars();
    let Some(first) = chars.next() else {
        return Err("key required".into());
    };
    if !first.is_ascii_alphabetic() {
        return Err("key must start with a letter".into());
    }
    if !chars.all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_' || c == '-') {
        return Err("key has invalid characters".into());
    }
    // Value may be empty (feature flags / toggles); length capped.
    if row.value.len() > 8192 {
        return Err("value too long".into());
    }
    Ok(())
}

pub fn validate_dict_type(row: &DictTypeRecord) -> Result<(), String> {
    let code = row.code.trim();
    let name = row.name.trim();
    if code.is_empty() {
        return Err("code required".into());
    }
    if name.is_empty() {
        return Err("name required".into());
    }
    if code.len() > 64 {
        return Err("code too long".into());
    }
    let mut chars = code.chars();
    let Some(first) = chars.next() else {
        return Err("code required".into());
    };
    if !first.is_ascii_alphabetic() {
        return Err("code must start with a letter".into());
    }
    if !chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
        return Err("code has invalid characters".into());
    }
    Ok(())
}

pub fn validate_dict_item(row: &DictItemRecord) -> Result<(), String> {
    if row.type_code.trim().is_empty() {
        return Err("type_code required".into());
    }
    if row.label.trim().is_empty() {
        return Err("label required".into());
    }
    if row.value.trim().is_empty() {
        return Err("value required".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn param_key_rules() {
        assert!(validate_param(&ParamRecord {
            id: String::new(),
            key: "site.name".into(),
            value: "Forge".into(),
            remark: None,
        })
        .is_ok());
        assert!(validate_param(&ParamRecord {
            id: String::new(),
            key: "".into(),
            value: "x".into(),
            remark: None,
        })
        .is_err());
        assert!(validate_param(&ParamRecord {
            id: String::new(),
            key: "1bad".into(),
            value: "x".into(),
            remark: None,
        })
        .is_err());
        assert!(validate_param(&ParamRecord {
            id: String::new(),
            key: "bad key".into(),
            value: "x".into(),
            remark: None,
        })
        .is_err());
    }

    #[test]
    fn dict_type_and_item_rules() {
        assert!(validate_dict_type(&DictTypeRecord {
            id: String::new(),
            code: "order_status".into(),
            name: "Order status".into(),
        })
        .is_ok());
        assert!(validate_dict_type(&DictTypeRecord {
            id: String::new(),
            code: "".into(),
            name: "x".into(),
        })
        .is_err());
        assert!(validate_dict_item(&DictItemRecord {
            id: String::new(),
            type_code: "order_status".into(),
            label: "Open".into(),
            label_i18n: Default::default(),
            value: "open".into(),
            sort: 0,
        })
        .is_ok());
        assert!(validate_dict_item(&DictItemRecord {
            id: String::new(),
            type_code: "".into(),
            label: "Open".into(),
            label_i18n: Default::default(),
            value: "open".into(),
            sort: 0,
        })
        .is_err());
    }
}
