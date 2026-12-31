//! TypeScript model and client generation for projected Smithy HTTP services.

use serde_json::Value;
use smithplates_http_core::{
    self as core_http, Backend, Renderer, View, expose, external, external::Programs, model, name,
    namespace,
};
use std::path::Path;

#[cfg(test)]
use core_http::Strategy;

mod resources {
    include!(concat!(env!("OUT_DIR"), "/assets.rs"));
}
mod ts_client;
mod ts_models;

/// TypeScript decks, checked pages and renderer for the shared HTTP planner.
pub const BACKEND: Backend = Backend {
    language: "typescript",
    asset: resources::asset,
    http_page: resources::http_page,
    renderer: |_| Box::new(TypeScript),
};

/// Generate in memory from a Smithy 2.0 JSON AST and `{"typescript":{"http":...}}`.
/// `root` resolves explicitly enabled template directories. The caller publishes
/// the complete artifact tree on success.
pub fn generate(
    model: &Value,
    settings: &Value,
    root: &Path,
) -> Result<core_http::Generation, core_http::Diagnostic> {
    core_http::generate(BACKEND, model, settings, root)
}

struct TypeScript;

impl Renderer for TypeScript {
    fn render(&mut self, v: &View<'_>, programs: &mut Programs<'_>) -> Result<String, String> {
        match (v.language, v.role) {
            ("typescript", "models") => ts_models::render(v, programs),
            ("typescript", "client") => ts_client::render(v, programs),
            _ => Err(format!("no bundled renderer for {}", v.id)),
        }
    }
}
