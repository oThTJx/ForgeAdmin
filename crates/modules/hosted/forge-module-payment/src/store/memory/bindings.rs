use super::*;

#[async_trait::async_trait]
impl PaymentBindings for MemoryPaymentStore {
    async fn upsert_binding(
        &self,
        scope: &PaymentConfigScope,
        binding: PaymentBindingRecord,
    ) -> Result<(), String> {
        scope
            .validate_record_tenant(&binding.tenant_id)
            .map_err(|error| format!("PAYMENT_TENANT_CONFLICT: {error}"))?;
        let mut guard = self.bindings.lock().await;
        let existing = guard
            .iter()
            .find(|(_, (_, existing))| existing.id == binding.id)
            .map(|(key, (stored_scope, existing))| {
                (
                    key.clone(),
                    stored_scope.clone(),
                    existing.tenant_id.clone(),
                )
            });
        if let Some((key, stored_scope, tenant_id)) = existing {
            if &stored_scope != scope || tenant_id != binding.tenant_id {
                return Err("PAYMENT_TENANT_CONFLICT: binding id belongs to another scope".into());
            }
            guard.remove(&key);
        }
        if guard
            .values()
            .any(|(_, other)| other.public_id == binding.public_id && other.id != binding.id)
        {
            return Err("PAYMENT_PUBLIC_ID_CONFLICT: public id is already in use".into());
        }
        guard.insert(binding.public_id.clone(), (scope.clone(), binding));
        Ok(())
    }

    async fn list_bindings(
        &self,
        scope: &PaymentConfigScope,
    ) -> Result<Vec<PaymentBindingRecord>, String> {
        Ok(self
            .bindings
            .lock()
            .await
            .values()
            .filter(|(stored_scope, _)| stored_scope == scope)
            .map(|(_, binding)| binding.clone())
            .collect())
    }

    async fn list_tenant_ids(&self) -> Result<Vec<String>, String> {
        let tenants: std::collections::BTreeSet<_> = self
            .bindings
            .lock()
            .await
            .values()
            .map(|(_, binding)| binding.tenant_id.clone())
            .collect();
        Ok(tenants.into_iter().collect())
    }

    async fn upsert_method(
        &self,
        scope: &PaymentConfigScope,
        method: PaymentMethodRecord,
    ) -> Result<(), String> {
        scope
            .validate_record_tenant(&method.tenant_id)
            .map_err(|error| format!("PAYMENT_TENANT_CONFLICT: {error}"))?;
        let mut guard = self.methods.lock().await;
        let existing = guard
            .iter()
            .find(|(_, (_, existing))| existing.id == method.id)
            .map(|(key, (stored_scope, existing))| {
                (
                    key.clone(),
                    stored_scope.clone(),
                    existing.tenant_id.clone(),
                )
            });
        if let Some((key, stored_scope, tenant_id)) = existing {
            if &stored_scope != scope || tenant_id != method.tenant_id {
                return Err("PAYMENT_TENANT_CONFLICT: method id belongs to another scope".into());
            }
            guard.remove(&key);
        }
        if guard.values().any(|(_, existing)| {
            existing.binding_id == method.binding_id
                && existing.scene == method.scene
                && existing.id != method.id
        }) {
            return Err("PAYMENT_METHOD_SCENE_DUPLICATE".into());
        }
        guard.insert(
            (method.tenant_id.clone(), method.id.as_str().to_string()),
            (scope.clone(), method),
        );
        Ok(())
    }

    async fn get_method(
        &self,
        scope: &PaymentConfigScope,
        method_id: &PaymentMethodId,
    ) -> Result<Option<PaymentMethodRecord>, String> {
        let key = (
            scope.record_tenant_id().to_string(),
            method_id.as_str().to_string(),
        );
        Ok(self
            .methods
            .lock()
            .await
            .get(&key)
            .filter(|(stored_scope, _)| stored_scope == scope)
            .map(|(_, method)| method.clone()))
    }

    async fn list_methods(
        &self,
        scope: &PaymentConfigScope,
    ) -> Result<Vec<PaymentMethodRecord>, String> {
        Ok(self
            .methods
            .lock()
            .await
            .values()
            .filter(|(stored_scope, _)| stored_scope == scope)
            .map(|(_, method)| method.clone())
            .collect())
    }

    async fn get_binding(
        &self,
        scope: &PaymentConfigScope,
        binding_id: &PaymentBindingId,
    ) -> Result<Option<PaymentBindingRecord>, String> {
        Ok(self
            .bindings
            .lock()
            .await
            .values()
            .filter(|(stored_scope, _)| stored_scope == scope)
            .map(|(_, binding)| binding)
            .find(|binding| &binding.id == binding_id)
            .cloned())
    }
}
