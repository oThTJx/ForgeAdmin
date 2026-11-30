use super::error::{DiError, DiResult};
use super::key::ServiceKey;
use std::any::Any;
use std::sync::Arc;

/// Sized wrapper so `Arc<dyn Trait>` can be stored behind `dyn Any`.
pub(crate) struct ArcHolder<T: ?Sized + Send + Sync + 'static>(pub Arc<T>);

pub(crate) type ErasedInstance = Arc<dyn Any + Send + Sync>;

pub(crate) fn erase<T: ?Sized + Send + Sync + 'static>(value: Arc<T>) -> ErasedInstance {
    Arc::new(ArcHolder(value))
}

pub(crate) fn restore<T: ?Sized + Send + Sync + 'static>(
    erased: ErasedInstance,
    key: &ServiceKey,
) -> DiResult<Arc<T>> {
    erased
        .downcast::<ArcHolder<T>>()
        .map(|holder| {
            let ArcHolder(inner) = &*holder;
            Arc::clone(inner)
        })
        .map_err(|_| DiError::TypeRestore(key.clone()))
}
