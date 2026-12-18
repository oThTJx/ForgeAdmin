use super::*;

impl AdminPlane {
    pub fn new(live: SnapshotStore, secrets: Arc<dyn SecretStore>) -> Self {
        Self::with_options(AdminPlaneOptions {
            live,
            secrets,
            #[cfg(feature = "postgres")]
            store: None,
            credential_pool: None,
            prompts: None,
            budget: None,
            http: None,
        })
    }

    pub fn with_options(opts: AdminPlaneOptions) -> Self {
        let http =
            opts.http.unwrap_or_else(|| {
                Arc::new(GuardedHttpClient::new(EgressPolicy::default()).expect(
                    "egress HTTP client must initialize; refusing to fall back to test policy",
                ))
            });
        Self {
            state: Arc::new(Mutex::new(PlaneState::default())),
            live: opts.live,
            secrets: opts.secrets,
            #[cfg(feature = "postgres")]
            store: opts.store,
            credential_pool: opts.credential_pool,
            prompts: opts.prompts,
            budget: opts.budget,
            http,
        }
    }

    pub fn shared(live: SnapshotStore, secrets: Arc<dyn SecretStore>) -> Arc<Self> {
        Arc::new(Self::new(live, secrets))
    }

    pub fn shared_with_options(opts: AdminPlaneOptions) -> Arc<Self> {
        Arc::new(Self::with_options(opts))
    }

    pub fn live(&self) -> &SnapshotStore {
        &self.live
    }

    pub fn secrets(&self) -> Arc<dyn SecretStore> {
        Arc::clone(&self.secrets)
    }

    #[cfg(feature = "postgres")]
    pub fn store(&self) -> Option<&ControlPlaneStore> {
        self.store.as_ref()
    }

    pub fn republish(&self) -> Result<u64, AiError> {
        let candidate = self.candidate()?;
        let snap = self
            .live
            .build_and_publish(candidate)
            .map_err(|e| AiError::invalid_request(e.to_string()))?;
        Ok(snap.version)
    }

    pub(super) fn snapshot_state(&self) -> PlaneState {
        self.state.lock().expect("admin plane").clone()
    }

    /// Republish the live snapshot. On failure: hydrate from PG when durable,
    /// otherwise restore `rollback` so memory never stays ahead of the gateway.
    pub(super) async fn commit_live(&self, rollback: Option<PlaneState>) -> Result<u64, AiError> {
        match self.republish() {
            Ok(version) => Ok(version),
            Err(err) => {
                #[cfg(feature = "postgres")]
                if self.store.is_some() {
                    if self.hydrate_from_store().await.is_err() {
                        if let Some(prior) = rollback {
                            *self.state.lock().expect("admin plane") = prior;
                        }
                    }
                    return Err(err);
                }
                if let Some(prior) = rollback {
                    *self.state.lock().expect("admin plane") = prior;
                }
                Err(err)
            }
        }
    }

    pub fn candidate(&self) -> Result<ControlPlaneCandidate, AiError> {
        let state = self.state.lock().expect("admin plane");
        let mut candidate = ControlPlaneCandidate {
            connections: state
                .connections
                .iter()
                .filter(|((scope, _), _)| *scope == ConnectionScope::Deployment)
                .map(|((_, id), conn)| (id.clone(), conn.clone()))
                .collect(),
            deployments: state.deployments.clone(),
            ..ControlPlaneCandidate::default()
        };
        for route in &state.routes {
            if let Some(tenant) = &route.tenant_id {
                candidate
                    .routes
                    .insert_tenant(tenant.clone(), route.clone());
            } else {
                candidate.routes.insert_global(route.clone());
            }
        }
        for (key, prompt) in &state.prompts {
            candidate.prompts.by_key.insert(
                key.clone(),
                forge_model::PromptRecord {
                    key: key.clone(),
                    active_version: prompt.active_version.clone(),
                },
            );
        }
        candidate.admission_policies.by_id = state.rate_limits.clone();
        candidate.budget_policies.by_id = state.budgets.clone();
        Ok(candidate)
    }

    /// Replace in-memory state from a published candidate + credentials.
    pub fn replace_state(
        &self,
        candidate: ControlPlaneCandidate,
        credentials: Vec<ProviderCredential>,
        prompts: BTreeMap<String, PromptAdminRecord>,
    ) -> Result<u64, AiError> {
        self.replace_state_with_versions(
            candidate,
            credentials,
            prompts,
            BTreeMap::new(),
            BTreeMap::new(),
            Vec::new(),
        )
    }

    pub(super) fn replace_state_with_versions(
        &self,
        candidate: ControlPlaneCandidate,
        credentials: Vec<ProviderCredential>,
        prompts: BTreeMap<String, PromptAdminRecord>,
        connection_versions: BTreeMap<(ConnectionScope, String), u64>,
        deployment_versions: BTreeMap<String, u64>,
        scoped_connections: Vec<(ConnectionScope, ProviderConnection)>,
    ) -> Result<u64, AiError> {
        for conn in candidate.connections.values() {
            validate_base_url(&conn.base_url, false)?;
        }
        for (_, conn) in &scoped_connections {
            validate_base_url(&conn.base_url, false)?;
        }
        {
            let mut state = self.state.lock().expect("admin plane");
            let mut connections: BTreeMap<(ConnectionScope, String), ProviderConnection> =
                BTreeMap::new();
            for (id, conn) in &candidate.connections {
                connections.insert((ConnectionScope::Deployment, id.clone()), conn.clone());
            }
            for (scope, conn) in scoped_connections {
                connections.insert((scope, conn.id.clone()), conn);
            }
            state.connections = connections;
            state.deployments = candidate.deployments.clone();
            state.routes = candidate.routes.all().cloned().collect();
            state.rate_limits = candidate.admission_policies.by_id.clone();
            state.budgets = candidate.budget_policies.by_id.clone();
            state.prompts = prompts;
            state.credentials = credentials
                .into_iter()
                .map(|c| ((crate::ConnectionScope::Deployment, c.id.clone()), c))
                .collect();
            let versions: BTreeMap<(ConnectionScope, String), u64> = state
                .connections
                .keys()
                .map(|key| {
                    (
                        key.clone(),
                        connection_versions.get(key).copied().unwrap_or(1),
                    )
                })
                .collect();
            state.connection_versions = versions;
            state.deployment_versions = state
                .deployments
                .keys()
                .map(|id| {
                    (
                        id.clone(),
                        deployment_versions.get(id).copied().unwrap_or(1),
                    )
                })
                .collect();
        }
        if let Some(pool) = &self.credential_pool {
            for cred in self.credentials_for_pool() {
                pool.upsert(cred)?;
            }
        }
        self.republish()
    }

    #[cfg(feature = "postgres")]
    pub async fn hydrate_from_store(&self) -> Result<u64, AiError> {
        let Some(store) = &self.store else {
            return self.republish();
        };
        let candidate = store.load_candidate().await?;
        let credentials = store.load_credentials().await?;
        let prompts = store.load_prompt_admin().await?;
        let (connection_versions, deployment_versions) = store.load_resource_versions().await?;
        let scoped_connections = store.load_scoped_connections().await?;
        self.replace_state_with_versions(
            candidate,
            credentials,
            prompts,
            connection_versions,
            deployment_versions,
            scoped_connections,
        )
    }
}
