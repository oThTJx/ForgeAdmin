use super::*;

impl StoredFiles for MemoryFileStore {
    fn list(&self, query: FileListQuery) -> FileFuture<'_, FilePage> {
        Box::pin(async move {
            let guard = self.inner.lock().expect("poison");
            let mut rows: Vec<FileRecord> = guard
                .files
                .iter()
                .filter(|row| row.deleted_at_unix.is_none())
                .filter(|row| {
                    query
                        .data_scope
                        .map(|scope| row.data_scope == scope)
                        .unwrap_or(true)
                })
                .filter(|row| {
                    query
                        .tenant_id
                        .as_deref()
                        .map(|tenant| row.tenant_id == tenant)
                        .unwrap_or(true)
                })
                .filter(|row| {
                    query
                        .owner_id
                        .as_deref()
                        .map(|owner| row.uploaded_by.as_deref() == Some(owner))
                        .unwrap_or(true)
                })
                .filter(|row| {
                    query
                        .search
                        .as_deref()
                        .map(|needle| {
                            row.name
                                .to_ascii_lowercase()
                                .contains(&needle.to_ascii_lowercase())
                        })
                        .unwrap_or(true)
                })
                .cloned()
                .collect();
            rows.sort_by(|a, b| {
                b.created_at_unix
                    .cmp(&a.created_at_unix)
                    .then_with(|| a.id.cmp(&b.id))
            });
            let total = rows.len() as u64;
            let offset = query.offset as usize;
            let limit = query.limit as usize;
            let rows = rows.into_iter().skip(offset).take(limit).collect();
            Ok(FilePage { rows, total })
        })
    }

    fn insert(&self, record: FileRecord) -> FileFuture<'_, ()> {
        Box::pin(async move {
            self.inner.lock().expect("poison").files.push(record);
            Ok(())
        })
    }

    fn get(&self, id: String) -> FileFuture<'_, Option<FileRecord>> {
        Box::pin(async move {
            Ok(self
                .inner
                .lock()
                .expect("poison")
                .files
                .iter()
                .find(|r| r.id == id)
                .cloned())
        })
    }

    fn delete(&self, id: String) -> FileFuture<'_, ()> {
        Box::pin(async move {
            self.inner
                .lock()
                .expect("poison")
                .files
                .retain(|r| r.id != id);
            Ok(())
        })
    }

    fn mark_deleted(&self, id: String, deleted_at_unix: u64) -> FileFuture<'_, bool> {
        Box::pin(async move {
            let mut guard = self.inner.lock().expect("poison");
            let Some(row) = guard.files.iter_mut().find(|row| row.id == id) else {
                return Ok(false);
            };
            row.deleted_at_unix = Some(deleted_at_unix);
            Ok(true)
        })
    }

    fn list_deleted_before(&self, before_unix: u64, limit: u64) -> FileFuture<'_, Vec<FileRecord>> {
        Box::pin(async move {
            let mut rows: Vec<FileRecord> = self
                .inner
                .lock()
                .expect("poison")
                .files
                .iter()
                .filter(|row| {
                    row.deleted_at_unix
                        .is_some_and(|deleted| deleted < before_unix)
                })
                .cloned()
                .collect();
            rows.sort_by(|a, b| {
                a.deleted_at_unix
                    .cmp(&b.deleted_at_unix)
                    .then_with(|| a.id.cmp(&b.id))
            });
            rows.truncate(limit as usize);
            Ok(rows)
        })
    }

    fn purge_file(&self, id: String) -> FileFuture<'_, ()> {
        self.delete(id)
    }
}
