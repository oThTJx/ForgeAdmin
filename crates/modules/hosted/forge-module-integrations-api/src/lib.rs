//! Cross-module integration contracts for applications, merchant credentials,
//! and provider trust material.

mod catalog;
mod scope;
mod types;

pub use catalog::{IntegrationCatalog, IntegrationFuture};
pub use scope::IntegrationScope;
pub use types::{
    ApplicationId, IntegrationApplication, IntegrationApplicationType, IntegrationError,
    IntegrationSnapshot, MerchantCredential, MerchantCredentialId, ProviderKey, ProviderTrustKey,
    TrustKeyScope, TrustedKeyVersionId,
};
