use super::*;

impl UploadIntents for MemoryFileStore {
    fn create_upload_intent(&self, intent: FileUploadIntent) -> FileFuture<'_, ()> {
        Box::pin(async move {
            let mut guard = self.inner.lock().expect("poison");
            if guard.intents.iter().any(|i| i.id == intent.id) {
                return Err(format!("upload intent already exists: {}", intent.id));
            }
            guard.intents.push(intent);
            Ok(())
        })
    }

    fn get_upload_intent(&self, id: String) -> FileFuture<'_, Option<FileUploadIntent>> {
        Box::pin(async move {
            Ok(self
                .inner
                .lock()
                .expect("poison")
                .intents
                .iter()
                .find(|i| i.id == id)
                .cloned())
        })
    }

    fn delete_upload_intent(&self, id: String) -> FileFuture<'_, ()> {
        Box::pin(async move {
            self.inner
                .lock()
                .expect("poison")
                .intents
                .retain(|intent| intent.id != id);
            Ok(())
        })
    }

    fn claim_upload_intent(
        &self,
        id: String,
        now_unix: u64,
        lease_until_unix: u64,
    ) -> FileFuture<'_, FileUploadIntent> {
        Box::pin(async move {
            let mut guard = self.inner.lock().expect("poison");
            let intent = guard
                .intents
                .iter_mut()
                .find(|intent| intent.id == id)
                .ok_or_else(|| format!("upload intent not found: {id}"))?;
            match intent.phase {
                UploadIntentPhase::Uploaded => {
                    return Err(format!("upload intent already uploaded: {id}"))
                }
                UploadIntentPhase::Completed => {
                    return Err(format!("upload intent already completed: {id}"))
                }
                UploadIntentPhase::Uploading
                    if intent
                        .upload_lease_until_unix
                        .is_some_and(|lease| lease > now_unix) =>
                {
                    return Err(format!("upload intent has an active lease: {id}"))
                }
                UploadIntentPhase::Expired if now_unix > intent.expires_at_unix => {
                    return Err(format!("upload intent expired: {id}"))
                }
                UploadIntentPhase::Pending
                | UploadIntentPhase::Uploading
                | UploadIntentPhase::Expired => {}
            }
            if now_unix > intent.expires_at_unix {
                return Err(format!("upload intent expired: {id}"));
            }
            intent.phase = UploadIntentPhase::Uploading;
            intent.upload_lease_until_unix = Some(lease_until_unix);
            intent.uploaded_at_unix = None;
            Ok(intent.clone())
        })
    }

    fn mark_upload_intent_uploaded(&self, id: String, uploaded_at_unix: u64) -> FileFuture<'_, ()> {
        Box::pin(async move {
            let mut guard = self.inner.lock().expect("poison");
            let intent = guard
                .intents
                .iter_mut()
                .find(|intent| intent.id == id)
                .ok_or_else(|| format!("upload intent not found: {id}"))?;
            if intent.phase != UploadIntentPhase::Uploading {
                return Err(format!("upload intent is not uploading: {id}"));
            }
            intent.phase = UploadIntentPhase::Uploaded;
            intent.upload_lease_until_unix = None;
            intent.uploaded_at_unix = Some(uploaded_at_unix);
            Ok(())
        })
    }

    fn release_upload_claim(&self, id: String) -> FileFuture<'_, ()> {
        Box::pin(async move {
            if let Some(intent) = self
                .inner
                .lock()
                .expect("poison")
                .intents
                .iter_mut()
                .find(|intent| intent.id == id)
            {
                if intent.phase == UploadIntentPhase::Uploading {
                    intent.phase = UploadIntentPhase::Pending;
                    intent.upload_lease_until_unix = None;
                }
            }
            Ok(())
        })
    }

    fn complete_upload_intent(
        &self,
        id: String,
        record: FileRecord,
        quota_bytes_per_owner: u64,
    ) -> FileFuture<'_, CompleteOutcome> {
        Box::pin(async move {
            let mut guard = self.inner.lock().expect("poison");
            let idx = match guard.intents.iter().position(|i| i.id == id) {
                Some(idx) => idx,
                None => return Err(format!("upload intent not found: {id}")),
            };
            if guard.intents[idx].completed_at_unix.is_some()
                || guard.intents[idx].phase == UploadIntentPhase::Completed
            {
                return Ok(CompleteOutcome::AlreadyCompleted);
            }
            let phase = guard.intents[idx].phase;
            if !matches!(
                phase,
                UploadIntentPhase::Uploaded | UploadIntentPhase::Pending
            ) {
                return Err(format!("upload intent is not ready to complete: {id}"));
            }
            if guard.files.iter().any(|f| f.id == record.id) {
                return Err(format!("file already exists: {}", record.id));
            }
            if quota_bytes_per_owner > 0 {
                if let Some(owner) = record.uploaded_by.as_deref() {
                    let used = guard
                        .files
                        .iter()
                        .filter(|file| {
                            file.deleted_at_unix.is_none()
                                && file.tenant_id == record.tenant_id
                                && file.uploaded_by.as_deref() == Some(owner)
                        })
                        .map(|file| file.size)
                        .sum::<u64>();
                    if used.saturating_add(record.size) > quota_bytes_per_owner {
                        return Ok(CompleteOutcome::QuotaExceeded {
                            used,
                            size: record.size,
                            quota: quota_bytes_per_owner,
                        });
                    }
                }
            }
            guard.intents[idx].completed_at_unix = Some(now_unix());
            guard.intents[idx].phase = UploadIntentPhase::Completed;
            guard.intents[idx].file_id = Some(record.id.clone());
            guard.files.push(record);
            Ok(CompleteOutcome::Completed)
        })
    }

    fn owner_usage_bytes(
        &self,
        tenant_id: Option<String>,
        owner_id: String,
    ) -> FileFuture<'_, u64> {
        Box::pin(async move {
            let used = self
                .inner
                .lock()
                .expect("poison")
                .files
                .iter()
                .filter(|row| {
                    row.deleted_at_unix.is_none()
                        && tenant_id
                            .as_deref()
                            .map(|tenant| row.tenant_id == tenant)
                            .unwrap_or(true)
                        && row.uploaded_by.as_deref() == Some(owner_id.as_str())
                })
                .map(|row| row.size)
                .sum();
            Ok(used)
        })
    }

    fn claim_expired_intents(
        &self,
        now_unix: u64,
        retry_before_unix: u64,
    ) -> FileFuture<'_, Vec<FileUploadIntent>> {
        Box::pin(async move {
            let mut guard = self.inner.lock().expect("poison");
            let mut claimed = Vec::new();
            for intent in &mut guard.intents {
                if intent.completed_at_unix.is_none()
                    && intent.expires_at_unix < now_unix
                    && intent
                        .cleanup_attempted_at_unix
                        .map(|attempted| attempted < retry_before_unix)
                        .unwrap_or(true)
                {
                    intent.cleanup_attempted_at_unix = Some(now_unix);
                    intent.cleanup_error = None;
                    claimed.push(intent.clone());
                }
            }
            Ok(claimed)
        })
    }

    fn record_intent_cleanup_error(&self, id: String, error: String) -> FileFuture<'_, ()> {
        Box::pin(async move {
            if let Some(intent) = self
                .inner
                .lock()
                .expect("poison")
                .intents
                .iter_mut()
                .find(|intent| intent.id == id)
            {
                intent.cleanup_error = Some(error);
            }
            Ok(())
        })
    }
}
