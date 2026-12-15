//! Boot-time ApplicationSurface collection (mirrors menu feature gates).

use forge_admin_runtime::ApplicationSurface;

/// Surfaces for every App / platform module compiled into this host binary.
pub fn collected_application_surfaces() -> Vec<(String, ApplicationSurface)> {
    let mut out = Vec::new();
    out.push((
        forge_module_system::MODULE_ID.into(),
        forge_module_system::platform_application_surface(),
    ));
    #[cfg(feature = "module-mall")]
    out.push((
        forge_module_mall::MODULE_ID.into(),
        forge_module_mall::application_surface(),
    ));
    #[cfg(feature = "module-cms")]
    out.push((
        forge_module_cms::MODULE_ID.into(),
        forge_module_cms::application_surface(),
    ));
    #[cfg(feature = "crm")]
    out.push((
        forge_module_crm::MODULE_ID.into(),
        forge_module_crm::application_surface(),
    ));
    out
}
