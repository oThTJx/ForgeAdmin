//! Request body validation (ADR-017).

use crate::error::{WebError, WebResult};
use crate::extract::{FromRequest, Json};
use crate::RequestEnv;
use serde::de::DeserializeOwned;
use std::future::Future;
use std::pin::Pin;

/// Application types implement this for inbound DTO checks.
pub trait RequestValidate {
    fn validate(&self) -> Result<(), Vec<ValidationError>>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidationError {
    pub field: String,
    pub message: String,
}

impl ValidationError {
    pub fn new(field: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            field: field.into(),
            message: message.into(),
        }
    }
}

/// JSON body that must pass [`RequestValidate`] after deserialize.
pub struct ValidatedJson<T>(pub T);

impl<T> std::ops::Deref for ValidatedJson<T> {
    type Target = T;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl<T: DeserializeOwned + RequestValidate + Send + 'static> FromRequest for ValidatedJson<T> {
    fn from_request<'a>(
        env: &'a mut RequestEnv,
    ) -> Pin<Box<dyn Future<Output = WebResult<Self>> + Send + 'a>> {
        Box::pin(async move {
            let Json(value) = Json::<T>::from_request(env).await?;
            match value.validate() {
                Ok(()) => Ok(ValidatedJson(value)),
                Err(errors) => {
                    let msg = errors
                        .into_iter()
                        .map(|e| format!("{}: {}", e.field, e.message))
                        .collect::<Vec<_>>()
                        .join("; ");
                    Err(WebError::BadRequest(msg))
                }
            }
        })
    }
}

/// Helpers for hand-written validators.
pub mod rules {
    use super::ValidationError;

    pub fn required_str(field: &str, value: &str) -> Result<(), ValidationError> {
        if value.trim().is_empty() {
            Err(ValidationError::new(field, "must not be empty"))
        } else {
            Ok(())
        }
    }

    pub fn max_len(field: &str, value: &str, max: usize) -> Result<(), ValidationError> {
        if value.chars().count() > max {
            Err(ValidationError::new(
                field,
                format!("must be at most {max} characters"),
            ))
        } else {
            Ok(())
        }
    }

    pub fn collect(
        results: impl IntoIterator<Item = Result<(), ValidationError>>,
    ) -> Result<(), Vec<ValidationError>> {
        let errors: Vec<_> = results.into_iter().filter_map(Result::err).collect();
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
    }
}
