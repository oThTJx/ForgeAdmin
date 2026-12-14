//! Versioned prompt definitions and a restricted template compiler.

use std::collections::{BTreeMap, BTreeSet};

use forge_module_ai_api::{error_codes, AiError, ChatItem, ContentPart, MessageRole, PromptRef};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::route::PromptBinding;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PromptStatus {
    Draft,
    Published,
    Archived,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PromptVarType {
    String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PromptVariable {
    pub name: String,
    pub required: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<String>,
    #[serde(default = "default_string_type")]
    pub var_type: PromptVarType,
}

fn default_string_type() -> PromptVarType {
    PromptVarType::String
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PromptMessageTemplate {
    pub role: MessageRole,
    pub content: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PromptFragment {
    pub id: String,
    pub content: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PromptVersion {
    pub prompt_key: String,
    pub version: String,
    pub status: PromptStatus,
    pub messages: Vec<PromptMessageTemplate>,
    #[serde(default)]
    pub fragments: Vec<PromptFragment>,
    pub content_hash: String,
    pub created_by: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_schema: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub published_at_unix_ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PromptDefinition {
    pub key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub locale: Option<String>,
    #[serde(default)]
    pub variables: Vec<PromptVariable>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_schema: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_version: Option<String>,
    /// When false (default), unknown render variables fail closed.
    #[serde(default)]
    pub allow_extra: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CompiledPrompt {
    pub items: Vec<ChatItem>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_schema: Option<Value>,
    pub key: String,
    pub version: String,
    pub content_hash: String,
    pub locale: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct PromptStore {
    definitions: BTreeMap<PromptDefKey, PromptDefinition>,
    versions: BTreeMap<(String, String), PromptVersion>,
}

/// Hot-swappable prompt store shared by the gateway and admin plane.
pub type SharedPromptStore = std::sync::Arc<std::sync::RwLock<PromptStore>>;

pub fn shared_prompt_store() -> SharedPromptStore {
    std::sync::Arc::new(std::sync::RwLock::new(PromptStore::new()))
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct PromptDefKey {
    key: String,
    locale: Option<String>,
}

impl PromptStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn upsert_definition(&mut self, definition: PromptDefinition) {
        let k = PromptDefKey {
            key: definition.key.clone(),
            locale: definition.locale.clone(),
        };
        self.definitions.insert(k, definition);
    }

    pub fn put_draft(&mut self, mut version: PromptVersion) -> Result<(), AiError> {
        version.status = PromptStatus::Draft;
        version.content_hash = compute_content_hash(&version);
        version.published_at_unix_ms = None;
        let key = (version.prompt_key.clone(), version.version.clone());
        if let Some(existing) = self.versions.get(&key) {
            if existing.status == PromptStatus::Published {
                return Err(AiError::invalid_request(format!(
                    "published prompt `{}@{}` is immutable",
                    version.prompt_key, version.version
                )));
            }
            if existing.status == PromptStatus::Archived {
                return Err(AiError::invalid_request(format!(
                    "archived prompt `{}@{}` cannot be edited",
                    version.prompt_key, version.version
                )));
            }
        }
        self.versions.insert(key, version);
        Ok(())
    }

    pub fn publish(
        &mut self,
        prompt_key: &str,
        version: &str,
        published_at_unix_ms: u64,
    ) -> Result<&PromptVersion, AiError> {
        let key = (prompt_key.to_string(), version.to_string());
        let entry = self.versions.get_mut(&key).ok_or_else(|| {
            AiError::new(
                error_codes::AI_PROMPT_NOT_FOUND,
                format!("prompt version `{prompt_key}@{version}` not found"),
            )
        })?;
        if entry.status == PromptStatus::Published {
            return Err(AiError::invalid_request(format!(
                "prompt `{prompt_key}@{version}` is already published"
            )));
        }
        entry.status = PromptStatus::Published;
        entry.published_at_unix_ms = Some(published_at_unix_ms);
        entry.content_hash = compute_content_hash(entry);

        if let Some(def) = self.definitions.get_mut(&PromptDefKey {
            key: prompt_key.to_string(),
            locale: None,
        }) {
            def.active_version = Some(version.to_string());
        }
        Ok(self.versions.get(&key).expect("just inserted"))
    }

    pub fn get_version(&self, prompt_key: &str, version: &str) -> Option<&PromptVersion> {
        self.versions
            .get(&(prompt_key.to_string(), version.to_string()))
    }

    pub fn resolve_definition(
        &self,
        prompt_key: &str,
        locale: Option<&str>,
    ) -> Result<(&PromptDefinition, Option<String>), AiError> {
        let candidates = locale_fallback_chain(locale);
        for loc in &candidates {
            if let Some(def) = self.definitions.get(&PromptDefKey {
                key: prompt_key.to_string(),
                locale: loc.clone(),
            }) {
                return Ok((def, loc.clone()));
            }
        }
        Err(AiError::new(
            error_codes::AI_PROMPT_NOT_FOUND,
            format!("prompt `{prompt_key}` not found for locale chain"),
        ))
    }
}

pub fn compile_prompt(
    store: &PromptStore,
    binding: &PromptBinding,
    variables: &BTreeMap<String, Value>,
    locale: Option<&str>,
) -> Result<CompiledPrompt, AiError> {
    let (definition, resolved_locale) = store.resolve_definition(&binding.prompt_key, locale)?;
    let version_id = binding
        .version
        .clone()
        .or_else(|| definition.active_version.clone())
        .ok_or_else(|| {
            AiError::new(
                error_codes::AI_PROMPT_NOT_FOUND,
                format!("prompt `{}` has no version binding", binding.prompt_key),
            )
        })?;
    let version = store
        .get_version(&binding.prompt_key, &version_id)
        .ok_or_else(|| {
            AiError::new(
                error_codes::AI_PROMPT_NOT_FOUND,
                format!(
                    "prompt version `{}@{version_id}` not found",
                    binding.prompt_key
                ),
            )
        })?;
    if version.status == PromptStatus::Draft && binding.version.is_none() {
        return Err(AiError::invalid_request(format!(
            "active prompt `{}@{version_id}` is not published",
            binding.prompt_key
        )));
    }
    if version.status == PromptStatus::Archived {
        return Err(AiError::invalid_request(format!(
            "prompt `{}@{version_id}` is archived",
            binding.prompt_key
        )));
    }

    let rendered_vars = bind_variables(definition, variables)?;
    let fragment_map: BTreeMap<&str, &str> = version
        .fragments
        .iter()
        .map(|f| (f.id.as_str(), f.content.as_str()))
        .collect();

    let mut items = Vec::with_capacity(version.messages.len());
    for message in &version.messages {
        let content = render_template(&message.content, &rendered_vars, &fragment_map, 0)?;
        items.push(ChatItem::Message {
            role: message.role,
            content: vec![ContentPart::Text { text: content }],
        });
    }

    let output_schema = version
        .output_schema
        .clone()
        .or_else(|| definition.output_schema.clone());

    Ok(CompiledPrompt {
        items,
        output_schema,
        key: binding.prompt_key.clone(),
        version: version_id,
        content_hash: version.content_hash.clone(),
        locale: resolved_locale,
    })
}

pub fn prompt_ref(compiled: &CompiledPrompt) -> PromptRef {
    PromptRef {
        key: compiled.key.clone(),
        version: Some(compiled.version.clone()),
    }
}

fn bind_variables(
    definition: &PromptDefinition,
    variables: &BTreeMap<String, Value>,
) -> Result<BTreeMap<String, String>, AiError> {
    let declared: BTreeSet<&str> = definition
        .variables
        .iter()
        .map(|v| v.name.as_str())
        .collect();
    if !definition.allow_extra {
        for key in variables.keys() {
            if !declared.contains(key.as_str()) {
                return Err(AiError::new(
                    error_codes::AI_PROMPT_VALIDATION_FAILED,
                    format!("unknown prompt variable `{key}`"),
                ));
            }
        }
    }

    let mut out = BTreeMap::new();
    for var in &definition.variables {
        match variables.get(&var.name) {
            Some(value) => {
                out.insert(var.name.clone(), value_as_string(value)?);
            }
            None => {
                if let Some(default) = &var.default {
                    out.insert(var.name.clone(), default.clone());
                } else if var.required {
                    return Err(AiError::new(
                        error_codes::AI_PROMPT_VARIABLE_MISSING,
                        format!("missing required prompt variable `{}`", var.name),
                    ));
                }
            }
        }
    }
    if definition.allow_extra {
        for (key, value) in variables {
            if !out.contains_key(key) {
                out.insert(key.clone(), value_as_string(value)?);
            }
        }
    }
    Ok(out)
}

fn value_as_string(value: &Value) -> Result<String, AiError> {
    match value {
        Value::String(s) => Ok(s.clone()),
        Value::Number(n) => Ok(n.to_string()),
        Value::Bool(b) => Ok(b.to_string()),
        Value::Null => Ok(String::new()),
        _ => Err(AiError::new(
            error_codes::AI_PROMPT_VALIDATION_FAILED,
            "prompt variables must be scalar strings/numbers/bools",
        )),
    }
}

fn render_template(
    template: &str,
    variables: &BTreeMap<String, String>,
    fragments: &BTreeMap<&str, &str>,
    depth: u8,
) -> Result<String, AiError> {
    if depth > 4 {
        return Err(AiError::new(
            error_codes::AI_PROMPT_VALIDATION_FAILED,
            "prompt fragment include depth exceeded",
        ));
    }
    let mut out = String::with_capacity(template.len());
    let bytes = template.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'{' && i + 1 < bytes.len() && bytes[i + 1] == b'{' {
            let end = find_close(bytes, i + 2).ok_or_else(|| {
                AiError::new(
                    error_codes::AI_PROMPT_VALIDATION_FAILED,
                    "unclosed prompt placeholder",
                )
            })?;
            let raw = template[i + 2..end].trim();
            if raw.is_empty() {
                return Err(AiError::new(
                    error_codes::AI_PROMPT_VALIDATION_FAILED,
                    "empty prompt placeholder",
                ));
            }
            if let Some(frag) = raw.strip_prefix('>') {
                let frag_id = frag.trim();
                validate_ident(frag_id, "fragment")?;
                let content = fragments.get(frag_id).ok_or_else(|| {
                    AiError::new(
                        error_codes::AI_PROMPT_VALIDATION_FAILED,
                        format!("unknown prompt fragment `{frag_id}`"),
                    )
                })?;
                out.push_str(&render_template(content, variables, fragments, depth + 1)?);
            } else {
                validate_ident(raw, "variable")?;
                let value = variables.get(raw).ok_or_else(|| {
                    AiError::new(
                        error_codes::AI_PROMPT_VARIABLE_MISSING,
                        format!("missing required prompt variable `{raw}`"),
                    )
                })?;
                out.push_str(value);
            }
            i = end + 2;
            continue;
        }
        out.push(bytes[i] as char);
        i += 1;
    }
    Ok(out)
}

fn find_close(bytes: &[u8], start: usize) -> Option<usize> {
    let mut i = start;
    while i + 1 < bytes.len() {
        if bytes[i] == b'}' && bytes[i + 1] == b'}' {
            return Some(i);
        }
        i += 1;
    }
    None
}

fn validate_ident(raw: &str, kind: &str) -> Result<(), AiError> {
    if raw.is_empty()
        || !raw
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.' || c == '-')
        || raw.contains("{{")
        || raw.contains("}}")
        || raw.contains(' ')
        || raw.contains('(')
        || raw.contains('+')
        || raw.contains('|')
        || raw.contains('#')
        || raw.contains('/')
    {
        return Err(AiError::new(
            error_codes::AI_PROMPT_VALIDATION_FAILED,
            format!("unsupported prompt {kind} expression `{raw}`"),
        ));
    }
    Ok(())
}

fn locale_fallback_chain(locale: Option<&str>) -> Vec<Option<String>> {
    let mut out = Vec::new();
    if let Some(loc) = locale {
        let loc = loc.trim();
        if !loc.is_empty() {
            out.push(Some(loc.to_string()));
            if let Some((lang, _)) = loc.split_once(['_', '-']) {
                if !lang.is_empty() && lang != loc {
                    out.push(Some(lang.to_string()));
                }
            }
        }
    }
    out.push(None);
    out
}

fn compute_content_hash(version: &PromptVersion) -> String {
    prompt_content_hash(
        &version.messages,
        &version.fragments,
        version.output_schema.as_ref(),
    )
}

/// Stable hash over the parts that change prompt behaviour.
pub fn prompt_content_hash(
    messages: &[PromptMessageTemplate],
    fragments: &[PromptFragment],
    output_schema: Option<&Value>,
) -> String {
    let canonical = serde_json::json!({
        "messages": messages,
        "fragments": fragments,
        "output_schema": output_schema,
    });
    let bytes = serde_json::to_vec(&canonical).unwrap_or_default();
    let digest = Sha256::digest(bytes);
    hex::encode(digest)
}

/// Validate a draft that Admin is about to persist.
///
/// Fail closed before publishing: an empty message list, an undeclared
/// placeholder, or a fragment reference the Admin data model cannot store would
/// otherwise surface as a runtime error on the first production call.
pub fn validate_prompt_draft(
    messages: &[PromptMessageTemplate],
    variables: &[PromptVariable],
) -> Result<(), AiError> {
    if messages.is_empty() {
        return Err(AiError::new(
            error_codes::AI_PROMPT_VALIDATION_FAILED,
            "prompt requires at least one message",
        ));
    }
    validate_prompt_variables(variables)?;
    let mut declared = BTreeSet::new();
    for variable in variables {
        declared.insert(variable.name.as_str());
    }
    for message in messages {
        validate_template_placeholders(&message.content, &declared)?;
    }
    Ok(())
}

/// Validate declared variables independently of message content.
pub fn validate_prompt_variables(variables: &[PromptVariable]) -> Result<(), AiError> {
    let mut declared = BTreeSet::new();
    for variable in variables {
        validate_ident(&variable.name, "variable")?;
        if !declared.insert(variable.name.as_str()) {
            return Err(AiError::new(
                error_codes::AI_PROMPT_VALIDATION_FAILED,
                format!("duplicate prompt variable `{}`", variable.name),
            ));
        }
    }
    Ok(())
}

fn validate_template_placeholders(
    template: &str,
    declared: &BTreeSet<&str>,
) -> Result<(), AiError> {
    let bytes = template.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'{' && i + 1 < bytes.len() && bytes[i + 1] == b'{' {
            let end = find_close(bytes, i + 2).ok_or_else(|| {
                AiError::new(
                    error_codes::AI_PROMPT_VALIDATION_FAILED,
                    "unclosed prompt placeholder",
                )
            })?;
            let raw = template[i + 2..end].trim();
            if raw.is_empty() {
                return Err(AiError::new(
                    error_codes::AI_PROMPT_VALIDATION_FAILED,
                    "empty prompt placeholder",
                ));
            }
            if raw.starts_with('>') {
                return Err(AiError::new(
                    error_codes::AI_PROMPT_VALIDATION_FAILED,
                    "prompt fragments are not editable in Admin",
                ));
            }
            validate_ident(raw, "variable")?;
            if !declared.contains(raw) {
                return Err(AiError::new(
                    error_codes::AI_PROMPT_VALIDATION_FAILED,
                    format!("prompt uses undeclared variable `{raw}`"),
                ));
            }
            i = end + 2;
            continue;
        }
        i += 1;
    }
    Ok(())
}

mod hex {
    pub fn encode(bytes: impl AsRef<[u8]>) -> String {
        const HEX: &[u8; 16] = b"0123456789abcdef";
        let bytes = bytes.as_ref();
        let mut out = String::with_capacity(bytes.len() * 2);
        for b in bytes {
            out.push(HEX[(b >> 4) as usize] as char);
            out.push(HEX[(b & 0xf) as usize] as char);
        }
        out
    }
}
