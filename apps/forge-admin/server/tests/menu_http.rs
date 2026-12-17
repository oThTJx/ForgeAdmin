//! Menu HTTP route catalog contract (no `/admin/menus/all`).
//!
//! Menu management (`/admin/menus*`) is gated by `module-console`; the runtime
//! tree (`GET /admin/menus/tree`) stays in the kernel.

use forge_module_system::protected_route_catalog;

#[test]
fn menu_routes_are_registered_without_all_alias() {
    let catalog = protected_route_catalog();
    let keys: Vec<String> = catalog.routes().keys().cloned().collect();

    assert!(keys.iter().any(|k| k == "GET /admin/menus/tree"));
    assert!(!keys.iter().any(|k| k.contains("/admin/menus/all")));

    #[cfg(feature = "module-console")]
    {
        use http::Method;

        for key in [
            "GET /admin/menus",
            "POST /admin/menus",
            "PUT /admin/menus/{id}",
            "DELETE /admin/menus/{id}",
            "PUT /admin/menus/reorder",
        ] {
            assert!(keys.iter().any(|k| k == key), "{key} must exist");
        }
        assert_eq!(
            catalog.routes().get("PUT /admin/menus/reorder"),
            Some(&Method::PUT)
        );
        assert_eq!(catalog.routes().get("GET /admin/menus"), Some(&Method::GET));
    }
    #[cfg(not(feature = "module-console"))]
    {
        for key in [
            "GET /admin/menus",
            "POST /admin/menus",
            "PUT /admin/menus/{id}",
            "DELETE /admin/menus/{id}",
            "PUT /admin/menus/reorder",
        ] {
            assert!(
                !keys.iter().any(|k| k == key),
                "{key} must not exist without module-console"
            );
        }
    }
}
