//! Object storage contracts, policy, OpenDAL adapters, and backend registry.

mod object;
mod opendal;
mod registry;
mod signed_url;

pub use forge_contracts::storage::{
    now_unix_ms, ObjectBackendRef, ObjectByteStream, ObjectKey, ObjectMetadata, ObjectRead,
    ObjectStore, ObjectStoreError, ObjectStoreFuture, ObjectStoreResult, PutObject,
    SignUploadRequest, SignedUpload, UploadDelivery,
};
pub use object::{LocalObjectStore, MemoryObjectStore};
pub use opendal::{map_opendal_error, OpendalObjectStore};
pub use registry::ObjectStoreRegistry;
pub use signed_url::{sign_upload_token, verify_upload_token, TokenClaims};
