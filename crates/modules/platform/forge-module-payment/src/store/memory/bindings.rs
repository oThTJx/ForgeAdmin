use super::*;

#[async_trait::async_trait]
impl PaymentBindings for MemoryPaymentStore {
    async fn upsert_binding(&self, binding: PaymentBindingRecord) -> Result<(), String> {
        let mut guard = self.bindings.lock().await;
        let existing = guard
            .iter()
            .find(|(_, existing)| existing.id == binding.id)
            .map(|(key, existing)| (key.clone(), existing.tenant_id.clone()));
        if let Some((key, tenant_id)) = existing {
            if tenant_id != binding.tenant_id {
                return Err("PAYMENT_TENANT_CONFLICT: binding id belongs to another tenant".into());
            }
            guard.remove(&key);
        }
        if guard
            .values()
            .any(|other| other.public_id == binding.public_id && other.id != binding.id)
        {
            return Err("PAYMENT_PUBLIC_ID_CONFLICT: public id is already in use".into());
        }
        guard.insert(binding.public_id.clone(), binding);
        Ok(())
    }

    async fn list_bindings(&self, tenant_id: &str) -> Result<Vec<PaymentBindingRecord>, String> {
        Ok(self
            .bindings
            .lock()
            .await
            .values()
            .filter(|binding| binding.tenant_id == tenant_id)
            .cloned()
            .collect())
    }

    async fn list_tenant_ids(&self) -> Result<Vec<String>, String> {
        let tenants: std::collections::BTreeSet<_> = self
            .bindings
            .lock()
            .await
            .values()
            .map(|binding| binding.tenant_id.clone())
            .collect();
        Ok(tenants.into_iter().collect())
    }

    async fn upsert_method(&self, method: PaymentMethodRecord) -> Result<(), String> {
        let mut guard = self.methods.lock().await;
        if let Some((_, existing)) = guard.iter().find(|((_, id), _)| id == method.id.as_str()) {
            if existing.tenant_id != method.tenant_id {
                return Err("PAYMENT_TENANT_CONFLICT: method id belongs to another tenant".into());
            }
        }
        if guard.values().any(|existing| {
            existing.binding_id == method.binding_id
                && existing.scene == method.scene
                && existing.id != method.id
        }) {
            return Err("PAYMENT_METHOD_SCENE_DUPLICATE".into());
        }
        guard.insert(
            (method.tenant_id.clone(), method.id.as_str().to_string()),
            method,
        );
        Ok(())
    }

    async fn get_method(
        &self,
        tenant_id: &str,
        method_id: &PaymentMethodId,
    ) -> Result<Option<PaymentMethodRecord>, String> {
        Ok(self
            .methods
            .lock()
            .await
            .get(&(tenant_id.to_string(), method_id.as_str().to_string()))
            .cloned())
    }

    async fn list_methods(&self, tenant_id: &str) -> Result<Vec<PaymentMethodRecord>, String> {
        Ok(self
            .methods
            .lock()
            .await
            .values()
            .filter(|method| method.tenant_id == tenant_id)
            .cloned()
            .collect())
    }

    async fn get_binding(
        &self,
        tenant_id: &str,
        binding_id: &PaymentBindingId,
    ) -> Result<Option<PaymentBindingRecord>, String> {
        Ok(self
            .bindings
            .lock()
            .await
            .values()
            .find(|binding| binding.tenant_id == tenant_id && &binding.id == binding_id)
            .cloned())
    }
}
