//! Compiled Admin field validators (kind + FieldValidation constraints).

use crate::error::{AdminError, AdminResult};
use forge_contracts::admin::{FieldKind, FieldSpec, FieldValidation};
use forge_contracts::web::ValidationIssue;
use regex::Regex;
use serde_json::Value;

/// One field's compiled constraints, ready for request-time checks.
pub struct CompiledFieldValidator {
    pub field: String,
    kind: FieldKind,
    nullable: bool,
    min_length: Option<u64>,
    max_length: Option<u64>,
    min: Option<f64>,
    max: Option<f64>,
    pattern: Option<Regex>,
    enum_values: Vec<String>,
}

impl CompiledFieldValidator {
    pub fn compile(field: &FieldSpec) -> AdminResult<Self> {
        field
            .validate_definition(&field.key)
            .map_err(|e| AdminError::BadRequest(e.to_string()))?;
        let pattern = match &field.validation.pattern {
            Some(p) => Some(Regex::new(p).map_err(|_| {
                AdminError::BadRequest(format!("invalid pattern for field {}", field.key))
            })?),
            None => None,
        };
        Ok(Self {
            field: field.key.clone(),
            kind: field.kind,
            nullable: field.nullable,
            min_length: field.validation.min_length,
            max_length: field.validation.max_length,
            min: field.validation.min,
            max: field.validation.max,
            pattern,
            enum_values: field.validation.enum_values.clone(),
        })
    }

    pub fn from_parts(
        key: impl Into<String>,
        kind: FieldKind,
        nullable: bool,
        validation: &FieldValidation,
    ) -> AdminResult<Self> {
        let spec = FieldSpec {
            key: key.into(),
            kind,
            nullable,
            default: None,
            validation: validation.clone(),
            list: forge_contracts::admin::FieldVisibility::ReadWrite,
            form: forge_contracts::admin::FieldVisibility::ReadWrite,
            detail: forge_contracts::admin::FieldVisibility::ReadWrite,
            filterable: false,
            sortable: false,
            searchable: false,
            exportable: false,
            importable: false,
            read_permission: None,
            write_permission: None,
            filter_operators: Vec::new(),
            editor: None,
            labels: None,
        };
        Self::compile(&spec)
    }

    /// Validate one JSON value. At most one issue, in order:
    /// required → type → length → range → pattern → enum.
    pub fn validate(&self, value: &Value) -> Result<(), Vec<ValidationIssue>> {
        if value.is_null() {
            if self.nullable {
                return Ok(());
            }
            return Err(vec![self.issue("required", "must not be null")]);
        }

        match self.kind {
            FieldKind::Text => self.validate_text(value)?,
            FieldKind::Int => self.validate_int(value)?,
            FieldKind::Float => self.validate_float(value)?,
            FieldKind::Decimal => self.validate_decimal(value)?,
            FieldKind::Bool => {
                if !value.is_boolean() {
                    return Err(vec![self.issue("type", "must be a boolean")]);
                }
            }
            FieldKind::Uuid => self.validate_uuid(value)?,
            FieldKind::Date => self.validate_date(value)?,
            FieldKind::Timestamp => self.validate_timestamp(value)?,
            FieldKind::Enum => self.validate_enum(value)?,
            FieldKind::Json => {}
        }
        Ok(())
    }

    fn issue(&self, code: &str, message: &str) -> ValidationIssue {
        ValidationIssue::new(&self.field, code, message)
    }

    fn validate_text(&self, value: &Value) -> Result<(), Vec<ValidationIssue>> {
        let Some(s) = value.as_str() else {
            return Err(vec![self.issue("type", "must be a string")]);
        };
        let len = s.chars().count() as u64;
        if let Some(min) = self.min_length {
            if len < min {
                return Err(vec![self.issue("min_length", "shorter than min_length")]);
            }
        }
        if let Some(max) = self.max_length {
            if len > max {
                return Err(vec![self.issue("max_length", "longer than max_length")]);
            }
        }
        if let Some(re) = &self.pattern {
            if !re.is_match(s) {
                return Err(vec![self.issue("pattern", "does not match pattern")]);
            }
        }
        Ok(())
    }

    fn validate_int(&self, value: &Value) -> Result<(), Vec<ValidationIssue>> {
        let Some(n) = value.as_i64().or_else(|| value.as_u64().map(|u| u as i64)) else {
            return Err(vec![self.issue("type", "must be an integer")]);
        };
        // Reject fractional JSON numbers that coerce via as_f64 only.
        if let Some(f) = value.as_f64() {
            if f.fract() != 0.0 {
                return Err(vec![self.issue("type", "must be an integer")]);
            }
        }
        self.check_range(n as f64)
    }

    fn validate_float(&self, value: &Value) -> Result<(), Vec<ValidationIssue>> {
        let Some(f) = value.as_f64() else {
            return Err(vec![self.issue("type", "must be a finite number")]);
        };
        if !f.is_finite() {
            return Err(vec![self.issue("type", "must be a finite number")]);
        }
        self.check_range(f)
    }

    fn validate_decimal(&self, value: &Value) -> Result<(), Vec<ValidationIssue>> {
        let f = match value {
            Value::Number(n) => n.as_f64().filter(|v| v.is_finite()),
            Value::String(s) => s.trim().parse::<f64>().ok().filter(|v| v.is_finite()),
            _ => None,
        };
        let Some(f) = f else {
            return Err(vec![
                self.issue("type", "must be a decimal number or string")
            ]);
        };
        self.check_range(f)
    }

    fn check_range(&self, f: f64) -> Result<(), Vec<ValidationIssue>> {
        if let Some(min) = self.min {
            if f < min {
                return Err(vec![self.issue("min", "below minimum")]);
            }
        }
        if let Some(max) = self.max {
            if f > max {
                return Err(vec![self.issue("max", "above maximum")]);
            }
        }
        Ok(())
    }

    fn validate_uuid(&self, value: &Value) -> Result<(), Vec<ValidationIssue>> {
        let Some(s) = value.as_str() else {
            return Err(vec![self.issue("type", "must be a UUID string")]);
        };
        if uuid::Uuid::parse_str(s).is_err() {
            return Err(vec![self.issue("type", "must be a valid UUID")]);
        }
        Ok(())
    }

    fn validate_date(&self, value: &Value) -> Result<(), Vec<ValidationIssue>> {
        let Some(s) = value.as_str() else {
            return Err(vec![self.issue("type", "must be a YYYY-MM-DD string")]);
        };
        if !is_valid_ymd(s) {
            return Err(vec![self.issue("type", "must be a valid Gregorian date")]);
        }
        Ok(())
    }

    fn validate_timestamp(&self, value: &Value) -> Result<(), Vec<ValidationIssue>> {
        match value {
            Value::Number(n) => {
                if n.as_i64().is_some() || n.as_u64().is_some() {
                    Ok(())
                } else {
                    Err(vec![self.issue("type", "must be Unix seconds or RFC 3339")])
                }
            }
            Value::String(s) => {
                if is_rfc3339(s) {
                    Ok(())
                } else {
                    Err(vec![self.issue("type", "must be Unix seconds or RFC 3339")])
                }
            }
            _ => Err(vec![self.issue("type", "must be Unix seconds or RFC 3339")]),
        }
    }

    fn validate_enum(&self, value: &Value) -> Result<(), Vec<ValidationIssue>> {
        let Some(s) = value.as_str() else {
            return Err(vec![self.issue("type", "must be a string")]);
        };
        if !self.enum_values.iter().any(|v| v == s) {
            return Err(vec![self.issue("enum", "not an allowed enum value")]);
        }
        Ok(())
    }
}

fn is_valid_ymd(s: &str) -> bool {
    let parts: Vec<_> = s.split('-').collect();
    if parts.len() != 3 || parts[0].len() != 4 || parts[1].len() != 2 || parts[2].len() != 2 {
        return false;
    }
    let Ok(y) = parts[0].parse::<i32>() else {
        return false;
    };
    let Ok(m) = parts[1].parse::<u32>() else {
        return false;
    };
    let Ok(d) = parts[2].parse::<u32>() else {
        return false;
    };
    if !(1..=12).contains(&m) || d == 0 {
        return false;
    }
    let leap = y % 4 == 0 && (y % 100 != 0 || y % 400 == 0);
    let max_d = match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return false,
    };
    d <= max_d
}

fn is_rfc3339(s: &str) -> bool {
    // Minimal structural check + digit/date presence; full calendar validated via date prefix when present.
    let bytes = s.as_bytes();
    if bytes.len() < 20 {
        return false;
    }
    // YYYY-MM-DDTHH:MM:SS...
    let b = bytes;
    if b[4] != b'-'
        || b[7] != b'-'
        || (b[10] != b'T' && b[10] != b't')
        || b[13] != b':'
        || b[16] != b':'
    {
        return false;
    }
    if !is_valid_ymd(&s[..10]) {
        return false;
    }
    // Must end with Z or have a timezone offset.
    let last = s.chars().last().unwrap_or('\0');
    last == 'Z' || last == 'z' || s.contains('+') || s.rfind('-').map(|i| i > 10).unwrap_or(false)
}
