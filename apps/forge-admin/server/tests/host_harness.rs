//! Host harness library surface — modules must be reachable without HTTP/Postgres.

use forge_admin_server::{app, config, runtime};

#[test]
fn host_modules_are_library_visible() {
    // Compile-time: `app` / `config` / `runtime` resolve via the library crate.
    // Runtime: touch public symbols without starting the server or opening sockets.
    let _ = std::any::type_name_of_val(&app::run);
    let _ = std::any::type_name::<config::AppConfig>();
    let _ = runtime::RoleRuntime::default();
}
