//! Declares a remote extension manifest without host/database coupling.

use forge_extension_api::{ExtensionKind, ExtensionManifest};

fn main() {
    let mut manifest = ExtensionManifest::compiled("forge.extension.demo.remote", "0.1.0");
    manifest.kind = ExtensionKind::Remote;
    manifest.endpoint = Some("https://ext.example/v1".into());
    manifest.capabilities = vec!["resource.query".into()];
    manifest.validate().expect("valid remote manifest");
    println!(
        "remote extension {} @ {}",
        manifest.id,
        manifest.endpoint.as_deref().unwrap()
    );
}
