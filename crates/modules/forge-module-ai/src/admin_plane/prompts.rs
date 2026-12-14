use super::*;

impl AdminPlane {
    pub fn list_prompts(&self) -> Vec<PromptAdminRecord> {
        self.state
            .lock()
            .expect("admin plane")
            .prompts
            .values()
            .cloned()
            .collect()
    }

    pub async fn upsert_prompt(&self, prompt: PromptAdminRecord) -> Result<(), AiError> {
        let display_name = prompt.display_name.trim().to_string();
        if display_name.is_empty() {
            return Err(AiError::invalid_request("display_name is required"));
        }
        validate_prompt_key(&prompt.key)?;
        validate_prompt_variables(&prompt.variables)?;
        if prompt.versions.is_empty() {
            return Err(AiError::invalid_request(
                "prompt requires at least one version",
            ));
        }
        let existing = {
            self.state
                .lock()
                .expect("admin plane")
                .prompts
                .get(&prompt.key)
                .cloned()
        };

        let mut seen = std::collections::BTreeSet::new();
        let mut drafts: Vec<(String, Value, String)> = Vec::new();
        let mut versions_out: Vec<PromptVersionView> = Vec::new();
        for version in &prompt.versions {
            validate_prompt_version_id(&version.version_id)?;
            if !seen.insert(version.version_id.clone()) {
                return Err(AiError::invalid_request(format!(
                    "duplicate prompt version `{}`",
                    version.version_id
                )));
            }
            if version.status != "draft" {
                let Some(stored) = existing.as_ref().and_then(|p| {
                    p.versions
                        .iter()
                        .find(|v| v.version_id == version.version_id)
                }) else {
                    return Err(AiError::invalid_request(format!(
                        "prompt version `{}` is introduced by publish, not upsert",
                        version.version_id
                    )));
                };
                if stored.status != version.status {
                    return Err(AiError::invalid_request(format!(
                        "prompt version `{}` status changes through publish",
                        version.version_id
                    )));
                }
                versions_out.push(stored.clone());
                continue;
            }
            if let Some(stored) = existing.as_ref().and_then(|p| {
                p.versions
                    .iter()
                    .find(|v| v.version_id == version.version_id)
            }) {
                if stored.status != "draft" {
                    return Err(AiError::invalid_request(format!(
                        "prompt version `{}` is immutable after publish",
                        version.version_id
                    )));
                }
            }
            let messages: Vec<PromptMessageTemplate> =
                serde_json::from_value(version.messages.clone()).map_err(|e| {
                    AiError::invalid_request(format!(
                        "prompt version `{}` messages: {e}",
                        version.version_id
                    ))
                })?;
            validate_prompt_draft(&messages, &prompt.variables)?;
            let content_hash = prompt_content_hash(&messages, &[], None);
            let messages = serde_json::to_value(&messages)
                .map_err(|e| AiError::invalid_request(e.to_string()))?;
            versions_out.push(PromptVersionView {
                version_id: version.version_id.clone(),
                status: "draft".into(),
                content_hash: content_hash.clone(),
                messages: messages.clone(),
            });
            drafts.push((version.version_id.clone(), messages, content_hash));
        }
        // Versions omitted by a client are preserved: saving one draft never
        // deletes another version or a published history row.
        if let Some(existing) = &existing {
            for version in &existing.versions {
                if !seen.contains(&version.version_id) {
                    versions_out.push(version.clone());
                }
            }
        }
        let active_version = existing
            .as_ref()
            .and_then(|current| current.active_version.clone());

        #[cfg(feature = "postgres")]
        if let Some(store) = &self.store {
            store
                .upsert_prompt_header(&prompt.key, &display_name, &prompt.variables)
                .await?;
            for (version_id, messages, content_hash) in &drafts {
                store
                    .upsert_prompt_draft(
                        &prompt.key,
                        version_id,
                        messages.clone(),
                        content_hash,
                        "admin",
                    )
                    .await?;
            }
        }
        let normalized = PromptAdminRecord {
            key: prompt.key,
            display_name,
            active_version,
            variables: prompt.variables,
            versions: versions_out,
        };
        let rollback = Some(self.snapshot_state());
        self.state
            .lock()
            .expect("admin plane")
            .prompts
            .insert(normalized.key.clone(), normalized);
        self.commit_live(rollback).await?;
        if !drafts.is_empty() {
            self.refresh_prompt_store().await?;
        }
        Ok(())
    }

    pub async fn publish_prompt_version(&self, key: &str, version_id: &str) -> Result<(), AiError> {
        let (messages, content_hash) = {
            let state = self.state.lock().expect("admin plane");
            let prompt = state
                .prompts
                .get(key)
                .ok_or_else(|| AiError::invalid_request("prompt not found"))?;
            let version = prompt
                .versions
                .iter()
                .find(|v| v.version_id == version_id)
                .ok_or_else(|| AiError::invalid_request("prompt version not found"))?;
            if version.status != "draft" {
                return Err(AiError::invalid_request("only draft versions can publish"));
            }
            let messages: Vec<PromptMessageTemplate> =
                serde_json::from_value(version.messages.clone())
                    .map_err(|e| AiError::invalid_request(format!("prompt messages: {e}")))?;
            validate_prompt_draft(&messages, &prompt.variables)?;
            let content_hash = prompt_content_hash(&messages, &[], None);
            (
                serde_json::to_value(&messages)
                    .map_err(|e| AiError::invalid_request(e.to_string()))?,
                content_hash,
            )
        };
        #[cfg(feature = "postgres")]
        if let Some(store) = &self.store {
            store
                .publish_prompt_version(key, version_id, &content_hash)
                .await?;
        }
        let rollback = Some(self.snapshot_state());
        {
            let mut state = self.state.lock().expect("admin plane");
            let prompt = state
                .prompts
                .get_mut(key)
                .ok_or_else(|| AiError::invalid_request("prompt not found"))?;
            let version = prompt
                .versions
                .iter_mut()
                .find(|v| v.version_id == version_id)
                .ok_or_else(|| AiError::invalid_request("prompt version not found"))?;
            version.status = "published".into();
            version.content_hash = content_hash;
            version.messages = messages;
            prompt.active_version = Some(version_id.into());
        }
        self.commit_live(rollback).await?;
        self.refresh_prompt_store().await?;
        Ok(())
    }

    pub(super) async fn refresh_prompt_store(&self) -> Result<(), AiError> {
        let Some(shared) = &self.prompts else {
            return Ok(());
        };
        #[cfg(feature = "postgres")]
        if let Some(store) = &self.store {
            let loaded = store.load_prompt_store().await?;
            let mut guard = shared.write().map_err(|_| {
                AiError::new(
                    forge_module_ai_api::error_codes::AI_PROMPT_VALIDATION_FAILED,
                    "prompt store lock poisoned",
                )
            })?;
            *guard = loaded;
        }
        #[cfg(not(feature = "postgres"))]
        let _ = shared;
        Ok(())
    }

    pub async fn delete_prompt(&self, key: &str) -> Result<(), AiError> {
        {
            let state = self.state.lock().expect("admin plane");
            if !state.prompts.contains_key(key) {
                return Err(AiError::invalid_request("prompt not found"));
            }
            if state.routes.iter().any(|route| {
                route
                    .prompt_binding
                    .as_ref()
                    .is_some_and(|binding| binding.prompt_key == key)
            }) {
                return Err(AiError::invalid_request(
                    "prompt is still bound to a route; unbind it first",
                ));
            }
        }
        #[cfg(feature = "postgres")]
        if let Some(store) = &self.store {
            store.delete_prompt(key).await?;
        }
        let rollback = Some(self.snapshot_state());
        self.state.lock().expect("admin plane").prompts.remove(key);
        self.commit_live(rollback).await?;
        self.refresh_prompt_store().await?;
        Ok(())
    }
}
