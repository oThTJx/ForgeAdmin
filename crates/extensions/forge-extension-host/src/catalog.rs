use forge_kernel::module::Module;
use std::sync::Arc;

/// Validated extensions exposed as ordinary kernel modules for host composition.
pub struct ExtensionCatalog {
    modules: Vec<Arc<dyn Module>>,
    validated_extensions: Vec<String>,
}

impl ExtensionCatalog {
    pub(crate) fn new(modules: Vec<Arc<dyn Module>>, validated_extensions: Vec<String>) -> Self {
        Self {
            modules,
            validated_extensions,
        }
    }

    pub fn validated_extensions(&self) -> &[String] {
        &self.validated_extensions
    }

    pub fn into_modules(self) -> Vec<Arc<dyn Module>> {
        self.modules
    }
}
