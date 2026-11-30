//! Snapshot of who enqueued a job   used at execute time (not the worker process identity).

use crate::job::JobPrincipal;
use forge_kernel::core::{AttrMap, EntryId, Identity};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct JobActor {
    pub user_id: Option<String>,
    pub entry: Option<String>,
    pub permissions: Vec<String>,
    pub perm_version: u64,
    #[serde(default)]
    pub attrs: BTreeMap<String, String>,
}

impl JobActor {
    pub fn from_principal(principal: &JobPrincipal) -> Self {
        Self {
            user_id: principal.identity.user_id.clone(),
            entry: principal.identity.entry.as_ref().map(|e| e.0.clone()),
            permissions: principal.permissions.clone(),
            perm_version: principal.identity.perm_version,
            attrs: principal
                .identity
                .attrs
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
        }
    }

    pub fn into_principal(self) -> JobPrincipal {
        let mut attrs = AttrMap::new();
        for (k, v) in self.attrs {
            attrs.insert(k, v);
        }
        JobPrincipal {
            identity: Identity {
                user_id: self.user_id,
                entry: self.entry.map(EntryId::new),
                attrs,
                perm_version: self.perm_version,
            },
            permissions: self.permissions,
        }
    }
}
