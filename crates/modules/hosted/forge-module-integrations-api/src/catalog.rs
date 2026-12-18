use crate::{
    ApplicationId, IntegrationApplication, IntegrationError, IntegrationScope, IntegrationSnapshot,
};
use std::future::Future;
use std::pin::Pin;

pub type IntegrationFuture<'a, T> =
    Pin<Box<dyn Future<Output = Result<T, IntegrationError>> + Send + 'a>>;

pub trait IntegrationCatalog: Send + Sync {
    fn load_snapshot<'a>(
        &'a self,
        scope: IntegrationScope,
    ) -> IntegrationFuture<'a, IntegrationSnapshot>;

    fn load_application<'a>(
        &'a self,
        id: &'a ApplicationId,
    ) -> IntegrationFuture<'a, Option<IntegrationApplication>>;
}
