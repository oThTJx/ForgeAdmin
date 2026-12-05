//! Admin projection of Capability contracts (Plan 4A).
//!
//! Builds compatibility [`AdminResourceSpec`]s from catalog-bound capabilities.
//! Legacy [`AdminResourceContribution`] resources win on `resource_id` collisions.

use std::collections::{BTreeMap, BTreeSet};

use forge_compose::CapabilityCatalog;
use forge_contracts::admin::{
    ActionSpec, AdminResourceSpec, LocalizedText, ResourceViews, ViewKind, ViewSpec,
};
use forge_contracts::capability::CapabilityKind;

/// Declares how a contribution-bound capability appears in Admin.
#[derive(Debug, Clone, PartialEq)]
pub struct AdminProjection {
    pub capability_id: String,
    pub version: semver::Version,
    pub resource_id: String,
    pub labels: LocalizedText,
    pub views: Vec<ViewSpec>,
    pub actions: Vec<ActionSpec>,
}

/// Module Contribution slot for Admin projections (additive to legacy resources).
#[derive(Debug, Default, Clone)]
pub struct AdminProjectionContribution {
    pub projections: Vec<AdminProjection>,
}

impl AdminProjectionContribution {
    pub fn from_projections(projections: Vec<AdminProjection>) -> Self {
        Self { projections }
    }

    pub fn merge(&mut self, other: Self) {
        self.projections.extend(other.projections);
    }
}

/// Frozen projection diagnostic / error codes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProjectionErrorCode {
    CapabilityMissing,
    KindUnsupported,
    Conflict,
}

impl ProjectionErrorCode {
    pub fn as_code(self) -> &'static str {
        match self {
            Self::CapabilityMissing => "PROJECTION_CAPABILITY_MISSING",
            Self::KindUnsupported => "PROJECTION_KIND_UNSUPPORTED",
            Self::Conflict => "PROJECTION_RESOURCE_CONFLICT",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProjectionError {
    CapabilityMissing(String),
    KindUnsupported(String),
    Conflict(String),
}

impl ProjectionError {
    pub fn code(&self) -> ProjectionErrorCode {
        match self {
            Self::CapabilityMissing(_) => ProjectionErrorCode::CapabilityMissing,
            Self::KindUnsupported(_) => ProjectionErrorCode::KindUnsupported,
            Self::Conflict(_) => ProjectionErrorCode::Conflict,
        }
    }

    pub fn as_code(&self) -> &'static str {
        self.code().as_code()
    }
}

impl std::fmt::Display for ProjectionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::CapabilityMissing(id) => write!(f, "capability `{id}` missing from catalog"),
            Self::KindUnsupported(msg) => write!(f, "unsupported projection kind: {msg}"),
            Self::Conflict(msg) => write!(f, "projection conflict: {msg}"),
        }
    }
}

impl std::error::Error for ProjectionError {}

/// Result of projecting capabilities into Admin resources.
#[derive(Debug, Clone, PartialEq)]
pub struct ProjectAdminOutput {
    pub resources: Vec<AdminResourceSpec>,
    /// Soft diagnostics (e.g. legacy resource_id collisions). Hard failures return `Err`.
    pub diagnostics: Vec<ProjectionError>,
}

/// Builds compatibility Admin resources from capability contracts.
///
/// Existing resources win on `resource_id` collisions (recorded as
/// [`ProjectionError::Conflict`]); they are never silently overwritten.
pub fn project_admin(
    catalog: &CapabilityCatalog,
    projections: &[AdminProjection],
    existing: &[AdminResourceSpec],
) -> Result<ProjectAdminOutput, ProjectionError> {
    let legacy_ids: BTreeSet<String> = existing.iter().map(|r| r.id.clone()).collect();
    let mut diagnostics = Vec::new();
    let mut buckets: BTreeMap<String, Vec<&AdminProjection>> = BTreeMap::new();

    for proj in projections {
        let Some(entry) = catalog.get(&proj.capability_id) else {
            return Err(ProjectionError::CapabilityMissing(proj.capability_id.clone()));
        };
        let kind = entry.binding.descriptor().kind;
        if !matches!(kind, CapabilityKind::Command | CapabilityKind::Query) {
            return Err(ProjectionError::KindUnsupported(format!(
                "capability `{}` kind {kind:?} cannot project to Admin",
                proj.capability_id
            )));
        }
        if legacy_ids.contains(&proj.resource_id) {
            diagnostics.push(ProjectionError::Conflict(format!(
                "resource_id `{}` kept from legacy AdminResourceContribution; projection for `{}` skipped",
                proj.resource_id, proj.capability_id
            )));
            continue;
        }
        buckets
            .entry(proj.resource_id.clone())
            .or_default()
            .push(proj);
    }

    let mut projected = Vec::new();
    for (resource_id, group) in buckets {
        projected.push(build_resource(catalog, &resource_id, &group)?);
    }

    let mut resources = existing.to_vec();
    resources.extend(projected);
    resources.sort_by(|a, b| a.id.cmp(&b.id));

    Ok(ProjectAdminOutput {
        resources,
        diagnostics,
    })
}

fn build_resource(
    catalog: &CapabilityCatalog,
    resource_id: &str,
    group: &[&AdminProjection],
) -> Result<AdminResourceSpec, ProjectionError> {
    let first = group
        .first()
        .copied()
        .expect("non-empty projection group");
    let entry = catalog
        .get(&first.capability_id)
        .ok_or_else(|| ProjectionError::CapabilityMissing(first.capability_id.clone()))?;
    let access = entry
        .binding
        .descriptor()
        .policy
        .permissions
        .first()
        .cloned()
        .or_else(|| {
            first
                .actions
                .first()
                .and_then(|a| a.permission.clone())
        })
        .unwrap_or_else(|| format!("{resource_id}.access"));

    let mut spec = AdminResourceSpec::new(resource_id, access).owner(entry.module_id.as_str());
    spec.labels = Some(first.labels.clone());
    spec.views = apply_views(&first.views);
    for proj in group {
        for action in &proj.actions {
            if !spec.actions.iter().any(|a| a.name == action.name) {
                spec.actions.push(action.clone());
            }
        }
        // Later projections may enable additional views.
        merge_views(&mut spec.views, &proj.views);
    }
    Ok(spec)
}

fn apply_views(views: &[ViewSpec]) -> ResourceViews {
    let mut out = ResourceViews {
        list: ViewSpec::disabled(ViewKind::List),
        create: ViewSpec::disabled(ViewKind::Create),
        edit: ViewSpec::disabled(ViewKind::Edit),
        detail: ViewSpec::disabled(ViewKind::Detail),
    };
    merge_views(&mut out, views);
    out
}

fn merge_views(target: &mut ResourceViews, views: &[ViewSpec]) {
    for v in views {
        let slot = match v.kind {
            ViewKind::List => &mut target.list,
            ViewKind::Create => &mut target.create,
            ViewKind::Edit => &mut target.edit,
            ViewKind::Detail => &mut target.detail,
            ViewKind::Export | ViewKind::Import => continue,
        };
        if v.enabled {
            *slot = v.clone();
        }
    }
}
