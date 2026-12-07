//! Authorized Admin metadata projection for shells and codegen.

use crate::error::AdminResult;
use crate::policy::{AdminPolicy, AdminPrincipal};
use crate::provider::AdminRuntime;
use crate::schema_export::build_admin_schema;
use crate::validation::{export_fields, import_fields};
use forge_contracts::admin::{
    ActionSpec, AdminResourceSpec, FieldSpec, FieldVisibility, RelationSpec, ViewKind,
    ADMIN_SPEC_VERSION,
};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;

/// Top-level Admin metadata document.
#[derive(Debug, Clone, Serialize)]
pub struct AdminMetaDocument {
    pub schema_version: u32,
    /// Checksum of the principal-projected meta body (changes with field ACL).
    pub checksum: String,
    /// Checksum of the full Admin schema artifact (same algorithm as
    /// `export-admin-schema` / `admin-schema.json`). Shells compare this for drift.
    pub artifact_checksum: String,
    pub resources: Vec<AdminMetaResource>,
}

/// One resource projected for the current principal.
#[derive(Debug, Clone, Serialize)]
pub struct AdminMetaResource {
    pub id: String,
    pub owner_id: String,
    pub access_permission: String,
    pub fields: Vec<AdminMetaField>,
    pub views: AdminMetaViews,
    pub filters: Vec<AdminMetaFilter>,
    pub relations: Vec<AdminMetaRelation>,
    pub actions: Vec<AdminMetaAction>,
    pub import_fields: Vec<String>,
    pub export_fields: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AdminMetaField {
    pub key: String,
    pub kind: String,
    pub list: FieldVisibility,
    pub form: FieldVisibility,
    pub detail: FieldVisibility,
    pub filterable: bool,
    pub sortable: bool,
    pub searchable: bool,
    pub exportable: bool,
    pub importable: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct AdminMetaViews {
    pub list: Vec<String>,
    pub create: Vec<String>,
    pub edit: Vec<String>,
    pub detail: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AdminMetaFilter {
    pub key: String,
    pub field: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct AdminMetaRelation {
    pub name: String,
    pub kind: String,
    pub target_resource: String,
    pub readable: bool,
    pub writable: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct AdminMetaAction {
    pub name: String,
    pub kind: String,
    pub visible: bool,
    pub accessible: bool,
    pub confirm: bool,
    pub require_audit: bool,
    pub require_idempotency: bool,
}

/// Builder for authorized Admin metadata.
pub struct AdminMeta;

impl AdminMeta {
    pub fn build(
        policy: &dyn AdminPolicy,
        principal: &AdminPrincipal,
        resources: &[AdminResourceSpec],
    ) -> AdminMetaDocument {
        let known: BTreeMap<&str, &AdminResourceSpec> =
            resources.iter().map(|r| (r.id.as_str(), r)).collect();
        let mut projected = Vec::new();
        for spec in resources {
            if !policy.can_access_resource(principal, spec).allowed() {
                continue;
            }
            projected.push(project_resource(policy, principal, spec, &known));
        }
        projected.sort_by(|a, b| a.id.cmp(&b.id));
        let body = json!({
            "schema_version": ADMIN_SPEC_VERSION,
            "resources": projected,
        });
        let checksum = checksum_of(&body);
        let artifact_checksum = build_admin_schema(resources).checksum;
        AdminMetaDocument {
            schema_version: ADMIN_SPEC_VERSION,
            checksum,
            artifact_checksum,
            resources: projected,
        }
    }
}

impl<P: AdminPolicy> AdminRuntime<P> {
    pub fn meta_document(&self, principal: &AdminPrincipal) -> AdminMetaDocument {
        let resources: Vec<AdminResourceSpec> = self.specs().cloned().collect();
        AdminMeta::build(self.policy(), principal, &resources)
    }

    pub fn meta_resource(
        &self,
        principal: &AdminPrincipal,
        resource_id: &str,
    ) -> AdminResult<AdminMetaResource> {
        let doc = self.meta_document(principal);
        doc.resources
            .into_iter()
            .find(|r| r.id == resource_id)
            .ok_or_else(|| crate::error::AdminError::ResourceNotFound(resource_id.to_string()))
    }
}

fn project_resource(
    policy: &dyn AdminPolicy,
    principal: &AdminPrincipal,
    spec: &AdminResourceSpec,
    known: &BTreeMap<&str, &AdminResourceSpec>,
) -> AdminMetaResource {
    let fields: Vec<AdminMetaField> = spec
        .fields
        .iter()
        .filter(|f| field_visible_anywhere(f))
        .filter(|f| can_read_field(principal, f))
        .map(project_field)
        .collect();

    let field_keys: BTreeMap<&str, &FieldSpec> = spec.field_map();
    let views = AdminMetaViews {
        list: view_fields(spec, ViewKind::List, principal),
        create: view_fields(spec, ViewKind::Create, principal),
        edit: view_fields(spec, ViewKind::Edit, principal),
        detail: view_fields(spec, ViewKind::Detail, principal),
    };

    let filters = spec
        .filters
        .iter()
        .filter_map(|f| {
            let field = field_keys.get(f.field.as_str())?;
            if !field.filterable || field.list == FieldVisibility::Hidden {
                return None;
            }
            if !can_read_field(principal, field) {
                return None;
            }
            Some(AdminMetaFilter {
                key: f.key.clone(),
                field: f.field.clone(),
            })
        })
        .collect();

    let relations = spec
        .relations
        .iter()
        .filter_map(|rel| project_relation(policy, principal, rel, known))
        .collect();

    let actions = project_actions(spec, principal);

    AdminMetaResource {
        id: spec.id.clone(),
        owner_id: spec.owner_id.clone(),
        access_permission: spec.permissions.access.clone(),
        fields,
        views,
        filters,
        relations,
        actions,
        import_fields: import_fields(spec, principal),
        export_fields: export_fields(spec, principal),
    }
}

fn project_field(field: &FieldSpec) -> AdminMetaField {
    AdminMetaField {
        key: field.key.clone(),
        kind: snake_case_enum(field.kind),
        list: field.list,
        form: field.form,
        detail: field.detail,
        filterable: field.filterable && field.list != FieldVisibility::Hidden,
        sortable: field.sortable && field.list != FieldVisibility::Hidden,
        searchable: field.searchable && field.list != FieldVisibility::Hidden,
        exportable: field.exportable && field.list != FieldVisibility::Hidden,
        importable: field.importable && field.form != FieldVisibility::Hidden,
    }
}

fn view_fields(
    spec: &AdminResourceSpec,
    view: ViewKind,
    principal: &AdminPrincipal,
) -> Vec<String> {
    let explicit = match view {
        ViewKind::List => &spec.views.list.fields,
        ViewKind::Create => &spec.views.create.fields,
        ViewKind::Edit => &spec.views.edit.fields,
        ViewKind::Detail => &spec.views.detail.fields,
        ViewKind::Export | ViewKind::Import => return Vec::new(),
    };
    let candidates: Vec<&FieldSpec> = if explicit.is_empty() {
        spec.fields.iter().collect()
    } else {
        explicit
            .iter()
            .filter_map(|k| spec.fields.iter().find(|f| f.key == *k))
            .collect()
    };
    candidates
        .into_iter()
        .filter(|f| visibility(f, view) != FieldVisibility::Hidden)
        .filter(|f| can_read_field(principal, f))
        .map(|f| f.key.clone())
        .collect()
}

fn visibility(field: &FieldSpec, view: ViewKind) -> FieldVisibility {
    match view {
        ViewKind::List => field.list,
        ViewKind::Create | ViewKind::Edit => field.form,
        ViewKind::Detail => field.detail,
        ViewKind::Export => {
            if field.exportable && field.list != FieldVisibility::Hidden {
                FieldVisibility::ReadOnly
            } else {
                FieldVisibility::Hidden
            }
        }
        ViewKind::Import => {
            if field.importable && field.form != FieldVisibility::Hidden {
                field.form
            } else {
                FieldVisibility::Hidden
            }
        }
    }
}

fn project_relation(
    policy: &dyn AdminPolicy,
    principal: &AdminPrincipal,
    rel: &RelationSpec,
    known: &BTreeMap<&str, &AdminResourceSpec>,
) -> Option<AdminMetaRelation> {
    let target = known.get(rel.target_resource.as_str())?;
    if !policy.can_access_resource(principal, target).allowed() {
        return None;
    }
    Some(AdminMetaRelation {
        name: rel.name.clone(),
        kind: snake_case_enum(rel.kind),
        target_resource: rel.target_resource.clone(),
        readable: rel.readable,
        writable: rel.writable,
    })
}

fn project_actions(spec: &AdminResourceSpec, principal: &AdminPrincipal) -> Vec<AdminMetaAction> {
    // Project every declared action with both flags so shells can hide
    // inaccessible / invisible ones client-side.
    spec.actions
        .iter()
        .map(|a| AdminMetaAction {
            name: a.name.clone(),
            kind: snake_case_enum(a.kind),
            visible: a.visible,
            accessible: action_accessible(principal, a),
            confirm: a.confirm,
            require_audit: a.require_audit,
            require_idempotency: a.require_idempotency,
        })
        .collect()
}

fn snake_case_enum<T: Serialize>(value: T) -> String {
    match serde_json::to_value(value) {
        Ok(Value::String(s)) => s,
        _ => String::new(),
    }
}

fn action_accessible(principal: &AdminPrincipal, action: &ActionSpec) -> bool {
    match &action.permission {
        Some(code) => principal.has_permission(code),
        None => false,
    }
}

fn field_visible_anywhere(field: &FieldSpec) -> bool {
    field.list != FieldVisibility::Hidden
        || field.form != FieldVisibility::Hidden
        || field.detail != FieldVisibility::Hidden
}

fn can_read_field(principal: &AdminPrincipal, field: &FieldSpec) -> bool {
    match &field.read_permission {
        Some(code) => principal.has_permission(code),
        None => true,
    }
}

fn checksum_of(value: &Value) -> String {
    let bytes = serde_json::to_vec(value).unwrap_or_default();
    let mut hash: u64 = 0xcbf29ce484222325;
    for b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{hash:016x}")
}
