//! Declarative product definitions (`products.toml`).

use forge_module_system::Product;
use std::path::Path;

#[derive(serde::Deserialize)]
struct ProductsFile {
    version: u32,
    #[serde(default, rename = "product")]
    product: Vec<Product>,
}

const EMBEDDED: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../products.toml"));

fn parse_products(raw: &str) -> Result<Vec<Product>, String> {
    let file: ProductsFile = toml::from_str(raw).map_err(|e| format!("products.toml: {e}"))?;
    if file.version != 1 {
        return Err(format!(
            "products.toml: unsupported version {}",
            file.version
        ));
    }
    Ok(file.product)
}

/// Load products from `path`, or the embedded `apps/forge-admin/products.toml`.
pub fn load_products(path: Option<&Path>) -> Result<Vec<Product>, String> {
    match path {
        Some(path) => {
            let raw = std::fs::read_to_string(path)
                .map_err(|e| format!("read {}: {e}", path.display()))?;
            parse_products(&raw)
        }
        None => parse_products(EMBEDDED),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_manifest_parses() {
        let products = load_products(None).expect("products");
        assert!(products.iter().any(|p| p.id == "commerce.suite"));
    }

    #[test]
    fn wrong_version_fails() {
        let err = parse_products("version = 2\n").unwrap_err();
        assert!(err.contains("version"), "{err}");
    }

    #[test]
    fn unknown_app_fails_at_catalog_build() {
        // Parsing succeeds; AppCatalog validation happens in ProductCatalog::build.
        let products = parse_products(
            "version = 1\n[[product]]\nid = \"x\"\ntitle = \"X\"\napps = [\"forge.app.nope\"]\n",
        )
        .unwrap();
        assert_eq!(products[0].id, "x");
    }
}
