//! Resolve messaging email/phone from user profile attrs.

use forge_auth::UserDirectory;
use forge_module_messaging_api::{ApiError, MsgFuture, RecipientContact, RecipientDirectory};
use std::sync::Arc;

/// Reads `email` and `phone`/`mobile` from [`forge_kernel::core::AttrMap`] on the account.
pub struct AttrRecipientDirectory {
    users: Arc<dyn UserDirectory>,
}

impl AttrRecipientDirectory {
    pub fn new(users: Arc<dyn UserDirectory>) -> Self {
        Self { users }
    }
}

impl RecipientDirectory for AttrRecipientDirectory {
    fn lookup<'a>(&'a self, user_id: &'a str) -> MsgFuture<'a, Option<RecipientContact>> {
        Box::pin(async move {
            let Some(account) = self
                .users
                .find_by_id(user_id)
                .await
                .map_err(|e| ApiError::Internal(e.to_string()))?
            else {
                return Ok(None);
            };
            if account.deleted {
                return Ok(None);
            }
            let email = account
                .attrs
                .get("email")
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            let phone = account
                .attrs
                .get("phone")
                .or_else(|| account.attrs.get("mobile"))
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            if email.is_none() && phone.is_none() {
                return Ok(None);
            }
            Ok(Some(RecipientContact { email, phone }))
        })
    }
}
