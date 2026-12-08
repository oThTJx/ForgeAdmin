use forge_admin_runtime::AdminError;
use forge_contracts::data::DataError;
use forge_web_axum::WebError;

fn status_for(err: AdminError) -> u16 {
    let web: WebError = err.into();
    web.status().as_u16()
}

fn code_for(err: AdminError) -> &'static str {
    let web: WebError = err.into();
    web.code()
}

#[test]
fn unique_violation_maps_to_409_conflict() {
    let err = AdminError::from_data(DataError::UniqueViolation("dup".into()));
    assert_eq!(status_for(err), 409);
    assert_eq!(
        code_for(AdminError::from_data(DataError::UniqueViolation(
            "dup".into()
        ))),
        "conflict"
    );
}

#[test]
fn foreign_key_maps_to_400_bad_request() {
    let err = AdminError::from_data(DataError::ForeignKeyViolation("fk".into()));
    assert_eq!(status_for(err), 400);
    assert_eq!(
        code_for(AdminError::from_data(DataError::ForeignKeyViolation(
            "fk".into()
        ))),
        "bad_request"
    );
}

#[test]
fn unavailable_maps_to_503() {
    let err = AdminError::from_data(DataError::Unavailable("down".into()));
    assert_eq!(status_for(err), 503);
    assert_eq!(
        code_for(AdminError::from_data(DataError::Unavailable("down".into()))),
        "unavailable"
    );
}

#[cfg(feature = "postgres")]
#[test]
fn pool_timeout_from_sqlx_is_unavailable() {
    let err = AdminError::from_sqlx(&sqlx::Error::PoolTimedOut);
    assert_eq!(status_for(err), 503);
}
