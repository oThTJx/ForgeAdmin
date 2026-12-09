//! Capability → Agent Tool projection (strict schema + policy gates).

use std::collections::BTreeMap;
use std::sync::Arc;

use forge_compose::CapabilityCatalog;
use forge_contracts::agent::{AgentApprovalPolicy, ToolOrigin, ToolSchema};
use forge_contracts::capability::{
    CapabilityInvokeContext, CapabilityKind, EffectClass, IdempotencyClass, SchemaRef,
};
use forge_contracts::canonical::canonical_json_sha256;
use jsonschema::Validator;
use serde_json::Value;

use crate::tool::{AgentPrincipal, IdempotencySupport, ToolDefinition};

const MAX_SCHEMA_BYTES: usize = 64 * 1024;
const MAX_SCHEMA_DEPTH: usize = 12;
const MAX_PATTERN_LEN: usize = 256;

/// Approval gate required before a projected tool may run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApprovalRequirement {
    None,
    Confirm,
    IndependentReview,
}

impl ApprovalRequirement {
    pub fn to_agent_policy(self) -> AgentApprovalPolicy {
        match self {
            Self::None => AgentApprovalPolicy::None,
            Self::Confirm => AgentApprovalPolicy::ConfirmByActor,
            Self::IndependentReview => AgentApprovalPolicy::IndependentReview,
        }
    }
}

/// Agent Tool projected from a contribution-bound Capability.
#[derive(Debug, Clone)]
pub struct CapabilityTool {
    pub capability_id: String,
    pub version: semver::Version,
    pub definition: ToolDefinition,
    pub effect: EffectClass,
    pub approval: ApprovalRequirement,
    pub idempotency: IdempotencyClass,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProjectionErrorCode {
    CapabilityMissing,
    KindUnsupported,
    ApprovalRequired,
    IdempotencyRequired,
    PolicyUnknown,
    SchemaMissing,
    SchemaInvalid,
    SchemaUnsafe,
    SchemaDrift,
    OutputSchemaInvalid,
}

impl ProjectionErrorCode {
    pub fn as_code(self) -> &'static str {
        match self {
            Self::CapabilityMissing => "PROJECTION_CAPABILITY_MISSING",
            Self::KindUnsupported => "PROJECTION_KIND_UNSUPPORTED",
            Self::ApprovalRequired => "PROJECTION_APPROVAL_REQUIRED",
            Self::IdempotencyRequired => "PROJECTION_IDEMPOTENCY_REQUIRED",
            Self::PolicyUnknown => "PROJECTION_POLICY_UNKNOWN",
            Self::SchemaMissing => "PROJECTION_SCHEMA_MISSING",
            Self::SchemaInvalid => "PROJECTION_SCHEMA_INVALID",
            Self::SchemaUnsafe => "PROJECTION_SCHEMA_UNSAFE",
            Self::SchemaDrift => "PROJECTION_SCHEMA_DRIFT",
            Self::OutputSchemaInvalid => "PROJECTION_OUTPUT_SCHEMA_INVALID",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProjectionError {
    CapabilityMissing(String),
    KindUnsupported(String),
    ApprovalRequired(String),
    IdempotencyRequired(String),
    PolicyUnknown(String),
    SchemaMissing(String),
    SchemaInvalid(String),
    SchemaUnsafe(String),
    SchemaDrift(String),
    OutputSchemaInvalid(String),
}

impl ProjectionError {
    pub fn code(&self) -> ProjectionErrorCode {
        match self {
            Self::CapabilityMissing(_) => ProjectionErrorCode::CapabilityMissing,
            Self::KindUnsupported(_) => ProjectionErrorCode::KindUnsupported,
            Self::ApprovalRequired(_) => ProjectionErrorCode::ApprovalRequired,
            Self::IdempotencyRequired(_) => ProjectionErrorCode::IdempotencyRequired,
            Self::PolicyUnknown(_) => ProjectionErrorCode::PolicyUnknown,
            Self::SchemaMissing(_) => ProjectionErrorCode::SchemaMissing,
            Self::SchemaInvalid(_) => ProjectionErrorCode::SchemaInvalid,
            Self::SchemaUnsafe(_) => ProjectionErrorCode::SchemaUnsafe,
            Self::SchemaDrift(_) => ProjectionErrorCode::SchemaDrift,
            Self::OutputSchemaInvalid(_) => ProjectionErrorCode::OutputSchemaInvalid,
        }
    }

    pub fn as_code(&self) -> &'static str {
        self.code().as_code()
    }
}

impl std::fmt::Display for ProjectionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::CapabilityMissing(id) => write!(f, "capability `{id}` missing"),
            Self::KindUnsupported(msg) => write!(f, "unsupported kind: {msg}"),
            Self::ApprovalRequired(id) => write!(f, "approval required for `{id}`"),
            Self::IdempotencyRequired(id) => write!(f, "idempotency required for `{id}`"),
            Self::PolicyUnknown(msg) => write!(f, "policy: {msg}"),
            Self::SchemaMissing(msg) => write!(f, "schema missing: {msg}"),
            Self::SchemaInvalid(msg) => write!(f, "schema invalid: {msg}"),
            Self::SchemaUnsafe(msg) => write!(f, "schema unsafe: {msg}"),
            Self::SchemaDrift(msg) => write!(f, "schema drift: {msg}"),
            Self::OutputSchemaInvalid(msg) => write!(f, "output schema invalid: {msg}"),
        }
    }
}

impl std::error::Error for ProjectionError {}

struct CompiledTool {
    tool: CapabilityTool,
    input: Option<Arc<Validator>>,
    output: Option<Arc<Validator>>,
}

/// Catalog-backed projected tool set with compiled validators.
pub struct CapabilityToolSet {
    tools: BTreeMap<String, CompiledTool>,
}

impl CapabilityToolSet {
    pub fn from_catalog(
        catalog: &CapabilityCatalog,
        allowed: &[String],
    ) -> Result<Self, ProjectionError> {
        // Empty allowlist → no tools (explicit opt-in). Callers that want the
        // full catalog must pass every known id.
        if allowed.is_empty() {
            return Ok(Self {
                tools: BTreeMap::new(),
            });
        }
        let allow: std::collections::HashSet<&str> =
            allowed.iter().map(String::as_str).collect();
        let mut tools = BTreeMap::new();
        for entry in catalog.iter() {
            let desc = entry.binding.descriptor();
            if !allow.contains(desc.id.as_str()) {
                continue;
            }
            let projected = project_descriptor(desc)?;
            let input = match &desc.input {
                Some(schema) => Some(Arc::new(compile_validator(&schema.document, &desc.id)?)),
                None => None,
            };
            let output = match &desc.output {
                Some(schema) => Some(Arc::new(compile_validator(&schema.document, &desc.id)?)),
                None => None,
            };
            tools.insert(
                projected.capability_id.clone(),
                CompiledTool {
                    tool: projected,
                    input,
                    output,
                },
            );
        }
        Ok(Self { tools })
    }

    pub fn get(&self, name: &str) -> Option<&CapabilityTool> {
        self.tools.get(name).map(|c| &c.tool)
    }

    pub fn iter(&self) -> impl Iterator<Item = &CapabilityTool> {
        self.tools.values().map(|c| &c.tool)
    }

    pub fn tools(&self) -> Vec<CapabilityTool> {
        self.tools.values().map(|c| c.tool.clone()).collect()
    }

    pub fn validate_input(&self, name: &str, value: &Value) -> Result<(), ProjectionError> {
        let compiled = self
            .tools
            .get(name)
            .ok_or_else(|| ProjectionError::CapabilityMissing(name.to_string()))?;
        match &compiled.input {
            Some(validator) => {
                if let Err(err) = validator.validate(value) {
                    return Err(ProjectionError::SchemaInvalid(format!(
                        "input for `{name}`: {err}"
                    )));
                }
                Ok(())
            }
            None => Err(ProjectionError::SchemaMissing(format!(
                "capability `{name}` has no input schema"
            ))),
        }
    }

    pub fn validate_output(&self, name: &str, value: &Value) -> Result<(), ProjectionError> {
        let compiled = self
            .tools
            .get(name)
            .ok_or_else(|| ProjectionError::CapabilityMissing(name.to_string()))?;
        match &compiled.output {
            Some(validator) => {
                if let Err(err) = validator.validate(value) {
                    return Err(ProjectionError::OutputSchemaInvalid(format!(
                        "output for `{name}`: {err}"
                    )));
                }
                Ok(())
            }
            None => Ok(()),
        }
    }
}

/// Derive Agent tools from the Capability catalog (Command/Query only).
pub fn capability_tools(
    catalog: &CapabilityCatalog,
) -> Result<Vec<CapabilityTool>, ProjectionError> {
    let ids: Vec<String> = catalog
        .iter()
        .map(|entry| entry.binding.descriptor().id.clone())
        .collect();
    CapabilityToolSet::from_catalog(catalog, &ids).map(|set| set.tools())
}

pub fn validate_capability_input(
    tool: &CapabilityTool,
    value: &Value,
) -> Result<(), ProjectionError> {
    let schema = &tool.definition.schema.parameters;
    let validator = compile_validator(schema, tool.capability_id.as_str())?;
    if let Err(err) = validator.validate(value) {
        return Err(ProjectionError::SchemaInvalid(format!(
            "input for `{}`: {err}",
            tool.capability_id
        )));
    }
    Ok(())
}

pub fn validate_capability_output(
    tool: &CapabilityTool,
    value: &Value,
) -> Result<(), ProjectionError> {
    let Some(schema) = &tool.definition.schema.output_schema else {
        return Ok(());
    };
    let validator = compile_validator(schema, tool.capability_id.as_str())?;
    if let Err(err) = validator.validate(value) {
        return Err(ProjectionError::OutputSchemaInvalid(format!(
            "output for `{}`: {err}",
            tool.capability_id
        )));
    }
    Ok(())
}

fn project_descriptor(
    desc: &forge_contracts::capability::CapabilityDescriptor,
) -> Result<CapabilityTool, ProjectionError> {
    match desc.kind {
        CapabilityKind::Command | CapabilityKind::Query => {}
        CapabilityKind::Event => {
            return Err(ProjectionError::KindUnsupported(format!(
                "capability `{}` is Event; Tool projection requires Command/Query",
                desc.id
            )));
        }
    }

    if desc.description.trim().is_empty() {
        return Err(ProjectionError::SchemaInvalid(format!(
            "capability `{}` missing description",
            desc.id
        )));
    }

    let input = desc.input.as_ref().ok_or_else(|| {
        ProjectionError::SchemaMissing(format!("capability `{}` missing input schema", desc.id))
    })?;
    enforce_schema_ref(input, &desc.id)?;
    enforce_safe_schema(&input.document, &desc.id, 0)?;

    if let Some(output) = &desc.output {
        enforce_schema_ref(output, &desc.id)?;
        enforce_safe_schema(&output.document, &desc.id, 0)?;
    }

    if desc.effect == EffectClass::Destructive && desc.idempotency != IdempotencyClass::Required {
        return Err(ProjectionError::IdempotencyRequired(desc.id.clone()));
    }

    let approval = approval_for_effect(desc.effect);
    if matches!(
        desc.effect,
        EffectClass::Mutating | EffectClass::External | EffectClass::Destructive
    ) && approval == ApprovalRequirement::None
    {
        return Err(ProjectionError::ApprovalRequired(desc.id.clone()));
    }

    let permission = desc
        .policy
        .permissions
        .first()
        .cloned()
        .unwrap_or_else(|| format!("{}.access", desc.id));

    let idempotency_support = map_idempotency(desc.idempotency);
    let schema = ToolSchema::from_parts(
        desc.id.clone(),
        desc.description.clone(),
        input.document.clone(),
        desc.output.as_ref().map(|s| s.document.clone()),
        ToolOrigin::Capability {
            id: desc.id.clone(),
            version: desc.version.clone(),
        },
        approval.to_agent_policy(),
        &permission,
        effect_str(desc.effect),
        idempotency_support.as_str(),
    );

    Ok(CapabilityTool {
        capability_id: desc.id.clone(),
        version: desc.version.clone(),
        definition: ToolDefinition::from_schema(schema, permission, idempotency_support),
        effect: desc.effect,
        approval,
        idempotency: desc.idempotency,
    })
}

fn map_idempotency(class: IdempotencyClass) -> IdempotencySupport {
    match class {
        IdempotencyClass::NotApplicable => IdempotencySupport::Unsupported,
        IdempotencyClass::Supported => IdempotencySupport::LocalKey,
        IdempotencyClass::Required => IdempotencySupport::NaturalKey,
    }
}

fn effect_str(effect: EffectClass) -> &'static str {
    match effect {
        EffectClass::ReadOnly => "ReadOnly",
        EffectClass::Mutating => "Mutating",
        EffectClass::Destructive => "Destructive",
        EffectClass::External => "External",
    }
}

fn approval_for_effect(effect: EffectClass) -> ApprovalRequirement {
    match effect {
        EffectClass::ReadOnly => ApprovalRequirement::None,
        EffectClass::Mutating | EffectClass::External => ApprovalRequirement::Confirm,
        EffectClass::Destructive => ApprovalRequirement::IndependentReview,
    }
}

fn enforce_schema_ref(schema: &SchemaRef, capability_id: &str) -> Result<(), ProjectionError> {
    let expected = canonical_json_sha256(&schema.document);
    if schema.checksum != expected {
        return Err(ProjectionError::SchemaDrift(format!(
            "capability `{capability_id}` schema `{}` checksum drift",
            schema.id
        )));
    }
    Ok(())
}

fn enforce_safe_schema(
    document: &Value,
    capability_id: &str,
    depth: usize,
) -> Result<(), ProjectionError> {
    if depth == 0 {
        let bytes = serde_json::to_vec(document).map_err(|e| {
            ProjectionError::SchemaInvalid(format!("capability `{capability_id}`: {e}"))
        })?;
        if bytes.len() > MAX_SCHEMA_BYTES {
            return Err(ProjectionError::SchemaUnsafe(format!(
                "capability `{capability_id}` schema exceeds {MAX_SCHEMA_BYTES} bytes"
            )));
        }
    }
    if depth > MAX_SCHEMA_DEPTH {
        return Err(ProjectionError::SchemaUnsafe(format!(
            "capability `{capability_id}` schema exceeds depth {MAX_SCHEMA_DEPTH}"
        )));
    }

    let obj = document.as_object().ok_or_else(|| {
        ProjectionError::SchemaUnsafe(format!(
            "capability `{capability_id}` schema must be a JSON object"
        ))
    })?;

    if let Some(reference) = obj.get("$ref").and_then(Value::as_str) {
        if reference.starts_with("http://") || reference.starts_with("https://") {
            return Err(ProjectionError::SchemaUnsafe(format!(
                "capability `{capability_id}` remote $ref is not allowed"
            )));
        }
    }

    if let Some(pattern) = obj.get("pattern").and_then(Value::as_str) {
        if pattern.len() > MAX_PATTERN_LEN {
            return Err(ProjectionError::SchemaUnsafe(format!(
                "capability `{capability_id}` pattern exceeds {MAX_PATTERN_LEN} chars"
            )));
        }
    }

    let type_is_object = obj
        .get("type")
        .map(|t| match t {
            Value::String(s) => s == "object",
            Value::Array(arr) => arr.iter().any(|v| v.as_str() == Some("object")),
            _ => false,
        })
        .unwrap_or(false);

    if depth == 0 && !type_is_object {
        return Err(ProjectionError::SchemaUnsafe(format!(
            "capability `{capability_id}` top-level schema type must be object"
        )));
    }

    if type_is_object || (depth == 0) {
        match obj.get("additionalProperties") {
            Some(Value::Bool(false)) => {}
            Some(Value::Object(_)) => {
                // Explicit typed map — recurse into the value schema.
                enforce_safe_schema(
                    obj.get("additionalProperties").expect("checked"),
                    capability_id,
                    depth + 1,
                )?;
            }
            Some(Value::Bool(true)) | None if type_is_object => {
                return Err(ProjectionError::SchemaUnsafe(format!(
                    "capability `{capability_id}` object schemas require additionalProperties=false or a typed map"
                )));
            }
            Some(_) if type_is_object => {
                return Err(ProjectionError::SchemaUnsafe(format!(
                    "capability `{capability_id}` additionalProperties must be false or a schema object"
                )));
            }
            _ => {}
        }
    }

    if let Some(props) = obj.get("properties").and_then(Value::as_object) {
        for child in props.values() {
            if child.is_object() {
                enforce_safe_schema(child, capability_id, depth + 1)?;
            }
        }
    }

    if let Some(items) = obj.get("items") {
        if items.is_object() {
            enforce_safe_schema(items, capability_id, depth + 1)?;
        }
    }

    Ok(())
}

fn compile_validator(schema: &Value, capability_id: &str) -> Result<Validator, ProjectionError> {
    jsonschema::draft202012::new(schema).map_err(|e| {
        ProjectionError::SchemaInvalid(format!(
            "capability `{capability_id}` schema compile failed: {e}"
        ))
    })
}

/// Strip forged tenant fields from model-supplied tool arguments.
pub fn strip_forged_tenant_args(mut args: Value) -> Value {
    if let Some(obj) = args.as_object_mut() {
        obj.remove("tenant_id");
        obj.remove("tenant");
        obj.remove("forge.tenant_id");
    }
    args
}

/// Invoke a projected tool through the catalog binding (single policy check site).
pub async fn invoke_capability_tool(
    catalog: &CapabilityCatalog,
    tool: &CapabilityTool,
    ctx: CapabilityInvokeContext,
    args: Value,
    principal: &AgentPrincipal,
) -> Result<Value, ProjectionError> {
    let entry = catalog
        .get(&tool.capability_id)
        .ok_or_else(|| ProjectionError::CapabilityMissing(tool.capability_id.clone()))?;

    if matches!(
        tool.effect,
        EffectClass::Mutating | EffectClass::External | EffectClass::Destructive
    ) && tool.approval == ApprovalRequirement::None
    {
        return Err(ProjectionError::ApprovalRequired(
            tool.capability_id.clone(),
        ));
    }
    if tool.effect == EffectClass::Destructive && tool.idempotency != IdempotencyClass::Required {
        return Err(ProjectionError::IdempotencyRequired(
            tool.capability_id.clone(),
        ));
    }

    if !principal.has_permission(&tool.definition.permission) {
        return Err(ProjectionError::PolicyUnknown(format!(
            "missing permission `{}`",
            tool.definition.permission
        )));
    }

    let args = strip_forged_tenant_args(args);
    validate_capability_input(tool, &args)?;

    let out = entry
        .binding
        .invoker()
        .invoke(ctx, args)
        .await
        .map_err(|e| ProjectionError::PolicyUnknown(e.to_string()))?;

    validate_capability_output(tool, &out)?;
    Ok(out)
}
