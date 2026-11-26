use std::any::TypeId;
use std::borrow::Cow;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::marker::PhantomData;

/// Identity of a registered service: contract type + optional qualifier.
#[derive(Clone, Debug, Eq)]
pub struct ServiceKey {
    contract: TypeId,
    contract_name: &'static str,
    qualifier: Option<Qualifier>,
}

impl PartialEq for ServiceKey {
    fn eq(&self, other: &Self) -> bool {
        self.contract == other.contract && self.qualifier == other.qualifier
    }
}

impl Hash for ServiceKey {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.contract.hash(state);
        self.qualifier.hash(state);
    }
}

impl fmt::Display for ServiceKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.contract_name)?;
        if let Some(q) = &self.qualifier {
            write!(f, "/{}", q.as_str())?;
        }
        Ok(())
    }
}

impl ServiceKey {
    pub fn of<T: ?Sized + 'static>() -> Self {
        Self {
            contract: TypeId::of::<T>(),
            contract_name: std::any::type_name::<T>(),
            qualifier: None,
        }
    }

    pub fn qualified<T: ?Sized + 'static>(qualifier: impl Into<Qualifier>) -> Self {
        Self {
            contract: TypeId::of::<T>(),
            contract_name: std::any::type_name::<T>(),
            qualifier: Some(qualifier.into()),
        }
    }

    pub fn contract_id(&self) -> TypeId {
        self.contract
    }

    pub fn qualifier(&self) -> Option<&Qualifier> {
        self.qualifier.as_ref()
    }

    pub fn contract_name(&self) -> &'static str {
        self.contract_name
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Qualifier {
    value: Cow<'static, str>,
}

impl Qualifier {
    pub fn new(value: impl Into<Cow<'static, str>>) -> Self {
        Self {
            value: value.into(),
        }
    }

    pub fn as_str(&self) -> &str {
        &self.value
    }
}

impl From<&'static str> for Qualifier {
    fn from(value: &'static str) -> Self {
        Self::new(value)
    }
}

impl From<String> for Qualifier {
    fn from(value: String) -> Self {
        Self::new(value)
    }
}

/// Typed handle so call sites keep `T` without scattering raw strings.
#[derive(Clone, Debug)]
pub struct ServiceHandle<T: ?Sized + 'static> {
    key: ServiceKey,
    _marker: PhantomData<fn() -> *const T>,
}

impl<T: ?Sized + 'static> ServiceHandle<T> {
    pub fn new() -> Self {
        Self {
            key: ServiceKey::of::<T>(),
            _marker: PhantomData,
        }
    }

    pub fn qualified(qualifier: impl Into<Qualifier>) -> Self {
        Self {
            key: ServiceKey::qualified::<T>(qualifier),
            _marker: PhantomData,
        }
    }

    pub fn key(&self) -> &ServiceKey {
        &self.key
    }
}

impl<T: ?Sized + 'static> Default for ServiceHandle<T> {
    fn default() -> Self {
        Self::new()
    }
}
