//! Typed validation for dictionary configuration surfaces.

use crate::catalog::{DictItemRecord, DictTypeRecord};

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
    fn dict_type_and_item_rules() {
        assert!(validate_dict_type(&DictTypeRecord {
            code: "order_status".into(),
            name: "Order status".into(),
            ..Default::default()
        })
        .is_ok());
        assert!(validate_dict_type(&DictTypeRecord {
            name: "x".into(),
            ..Default::default()
        })
        .is_err());
        assert!(validate_dict_item(&DictItemRecord {
            type_code: "order_status".into(),
            label: "Open".into(),
            value: "open".into(),
            ..Default::default()
        })
        .is_ok());
        assert!(validate_dict_item(&DictItemRecord {
            label: "Open".into(),
            value: "open".into(),
            ..Default::default()
        })
        .is_err());
    }
}
