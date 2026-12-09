//! XLSX report renderer for Prism (WASM plugin ABI `prism:report@0.1`).
//!
//! The host reads tags according to the declarative report config, builds a
//! [document](document::Document) and passes its JSON to this plugin. The
//! plugin lays the document out and returns XLSX bytes; writing the file is the
//! host's job.
//!
//! # Build
//!
//! ```sh
//! cargo build -p report-plugin-xlsx --target wasm32-wasip2 --profile wasm-plugin
//! ```
//!
//! Artifact:
//! `target/wasm32-wasip2/wasm-plugin/report_plugin_xlsx.wasm`.

mod document;
mod xlsx;

pub use document::*;

/// Render a JSON document into XLSX bytes.
pub fn render_document(json: &str) -> Result<Vec<u8>, String> {
    let document: Document =
        serde_json::from_str(json).map_err(|e| format!("cannot parse report document: {e}"))?;
    xlsx::render(&document)
}

#[cfg(target_family = "wasm")]
mod component {
    use report_sdk::{PluginInfo, ReportPlugin, export_plugin, log_error};

    struct XlsxPlugin;

    impl ReportPlugin for XlsxPlugin {
        fn info() -> PluginInfo {
            PluginInfo {
                name: env!("CARGO_PKG_NAME").into(),
                version: env!("CARGO_PKG_VERSION").into(),
                abi: report_sdk::ABI.into(),
            }
        }

        fn render(document: &str) -> Result<Vec<u8>, String> {
            crate::render_document(document).inspect_err(|error| log_error(error))
        }
    }

    export_plugin!(XlsxPlugin);
}
