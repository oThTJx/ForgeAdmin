//! Cross-module integration contracts for applications, merchant credentials,
//! and provider trust material.

mod catalog;
mod types;

pub use catalog::{IntegrationCatalog, IntegrationFuture};
pub use types::{
    ApplicationId, IntegrationApplication, IntegrationApplicationType, IntegrationError,
    IntegrationSnapshot, MerchantCredential, MerchantCredentialId, ProviderKey, ProviderTrustKey,
    TrustKeyScope, TrustedKeyVersionId,
};
