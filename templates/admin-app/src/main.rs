//! Thin Admin host template: load config, assemble runtime, print resource ids.
//!
//! Full product hosts wire `forge_web::UrlGenerator` after router assembly and
//! validate optional `FORGE_PUBLIC_URL` at config load (see forge-admin-server).

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    app::run().await
}
