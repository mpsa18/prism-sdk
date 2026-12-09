//! Rust SDK for Prism report WASM plugins (ABI `prism:report@0.1`).
//!
//! A report plugin is a pure renderer: the host reads tags according to the
//! report config, assembles a document (JSON) and calls [`ReportPlugin::render`].
//! The plugin returns the file bytes; the host writes them to disk. The plugin
//! has no tag, filesystem, network or clock access — the only side effect is a
//! diagnostic log ([`log_info`] and related functions).
//!
//! Minimal plugin:
//!
//! ```ignore
//! use report_sdk::{export_plugin, PluginInfo, ReportPlugin};
//!
//! struct Xlsx;
//!
//! impl ReportPlugin for Xlsx {
//!     fn render(document: &str) -> Result<Vec<u8>, String> {
//!         Ok(document.as_bytes().to_vec())
//!     }
//! }
//!
//! export_plugin!(Xlsx);
//! ```
//!
//! The crate is built for WASM only: on native platforms it is empty so that
//! `cargo check` across the workspace does not require a wasm environment.

#![cfg(target_family = "wasm")]

pub mod __bindings {
    wit_bindgen::generate!({
        world: "report-plugin",
        path: "../report-wit/wit",
        // The `export!` macro is invoked from the plugin crate (via
        // `export_plugin!`), so it must be visible outside report-sdk.
        pub_export_macro: true,
    });
}

pub use __bindings::prism::report::host::Level;
pub use __bindings::prism::report::types::PluginInfo;

/// ABI version implemented by plugins built with this SDK.
pub const ABI: &str = "0.1";

/// One report renderer. The host creates one WASM instance per report module.
pub trait ReportPlugin: 'static {
    /// Plugin identity.
    ///
    /// The default implementation lives in the SDK crate, so `env!` here
    /// resolves to `report-sdk`; override this method so the identity reflects
    /// your crate (see `crates/report-plugin-xlsx`).
    fn info() -> PluginInfo {
        PluginInfo {
            name: env!("CARGO_PKG_NAME").into(),
            version: env!("CARGO_PKG_VERSION").into(),
            abi: ABI.into(),
        }
    }

    /// Render the report document (JSON model) into file bytes.
    fn render(document: &str) -> Result<Vec<u8>, String>;
}

// ─── Logging (the only side effect of a plugin) ─────────────────────────────

/// Diagnostic log at the debug level.
pub fn log_debug(message: impl AsRef<str>) {
    __bindings::prism::report::host::log(Level::Debug, message.as_ref());
}

/// Diagnostic log at the info level.
pub fn log_info(message: impl AsRef<str>) {
    __bindings::prism::report::host::log(Level::Info, message.as_ref());
}

/// Diagnostic log at the warn level.
pub fn log_warn(message: impl AsRef<str>) {
    __bindings::prism::report::host::log(Level::Warn, message.as_ref());
}

/// Diagnostic log at the error level.
pub fn log_error(message: impl AsRef<str>) {
    __bindings::prism::report::host::log(Level::Error, message.as_ref());
}

// ─── Entry point export ──────────────────────────────────────────────────────

/// Export the [`ReportPlugin`] implementation as the WASM component
/// `prism:report/report`.
#[macro_export]
macro_rules! export_plugin {
    ($plugin:ty) => {
        const _: () = {
            // Internal export carrier: the user type must have no naming
            // requirements other than implementing `ReportPlugin`.
            struct __PrismReportExport;

            impl $crate::__bindings::exports::prism::report::report::Guest for __PrismReportExport {
                fn get_info() -> $crate::PluginInfo {
                    <$plugin as $crate::ReportPlugin>::info()
                }

                fn render(document: String) -> ::core::result::Result<::std::vec::Vec<u8>, String> {
                    <$plugin as $crate::ReportPlugin>::render(&document)
                }
            }

    $crate::__bindings::export!(__PrismReportExport with_types_in $crate::__bindings);
        };
    };
}
