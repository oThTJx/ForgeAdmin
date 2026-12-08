use crate::error::{WebError, WebResult};
use crate::extract::FromRequestParts;
use crate::RequestEnv;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

/// Resolve `T` from the current request DI scope / container.
pub struct Inject<T: ?Sized + Send + Sync + 'static>(pub Arc<T>);

impl<T: ?Sized + Send + Sync + 'static> std::ops::Deref for Inject<T> {
    type Target = T;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl<T: ?Sized + Send + Sync + 'static> FromRequestParts for Inject<T> {
    fn from_parts<'a>(
        env: &'a RequestEnv,
    ) -> Pin<Box<dyn Future<Output = WebResult<Self>> + Send + 'a>> {
        Box::pin(async move {
            let value = env.container.resolve::<T>().map_err(WebError::from)?;
            Ok(Inject(value))
        })
    }
}
