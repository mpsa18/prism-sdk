//! Rust SDK for Prism ML WASM plugins (ABI `prism:ml@0.1`).
//!
//! An ML plugin is inference in a sandbox: it owns an ONNX model (compiled by
//! Tract inside the Wasm guest), receives a feature vector in one `infer`
//! call, and returns the model outputs. The plugin has no access to tags,
//! files, network or clocks; the only side effect is a diagnostic log
//! ([`log_info`] and related functions).
//!
//! Minimal plugin:
//!
//! ```ignore
//! use ml_sdk::{export_ml_plugin, MlPlugin, ModelInfo};
//!
//! #[derive(Default)]
//! struct Scale;
//!
//! impl MlPlugin for Scale {
//!     fn load_model(&mut self, _bytes: Option<&[u8]>, _config: Option<&str>) -> Result<ModelInfo, String> {
//!         Ok(ModelInfo { input_size: 1, output_size: 1, details: None })
//!     }
//!
//!     fn infer(&mut self, features: &[f32]) -> Result<Vec<f32>, String> {
//!         Ok(vec![features.first().copied().unwrap_or(0.0) * 2.0])
//!     }
//! }
//!
//! export_ml_plugin!(Scale);
//! ```
//!
//! The crate is built for WASM only: on native platforms it is empty so that
//! `cargo check` across the workspace does not require a wasm environment.

#![cfg(target_family = "wasm")]

pub mod __bindings {
    wit_bindgen::generate!({
        world: "ml-plugin",
        path: "../ml-wit/wit",
        // The `export!` macro is invoked from the plugin crate (via
        // `export_ml_plugin!`), so it must be visible outside ml-sdk.
        pub_export_macro: true,
    });
}

use std::cell::RefCell;

pub use __bindings::prism::ml::host::Level;
pub use __bindings::prism::ml::types::{ModelInfo, PluginInfo};

/// ABI version implemented by plugins built with this SDK.
pub const ABI: &str = "0.1";

/// ML plugin: one instance per host plugin entry.
pub trait MlPlugin: Default + 'static {
    /// Plugin identity.
    ///
    /// The default implementation lives in the SDK crate, so `env!` here
    /// resolves to `ml-sdk`; override this method so the identity reflects
    /// your crate (see `crates/ml-plugin-example`).
    fn info() -> PluginInfo {
        PluginInfo {
            name: env!("CARGO_PKG_NAME").into(),
            version: env!("CARGO_PKG_VERSION").into(),
            abi: ABI.into(),
        }
    }

    /// Load or replace the model.
    ///
    /// `bytes = None` means the plugin should use its embedded model. The
    /// implementation must swap the model only on success: on error the host
    /// keeps running the previous model and reports the failure in metrics.
    fn load_model(
        &mut self,
        bytes: Option<&[u8]>,
        config: Option<&str>,
    ) -> Result<ModelInfo, String>;

    /// One inference call: features -> outputs.
    fn infer(&mut self, features: &[f32]) -> Result<Vec<f32>, String>;
}

// ─── Logging (the only side effect of a plugin) ─────────────────────────────

/// Diagnostic log at the debug level.
pub fn log_debug(message: impl AsRef<str>) {
    __bindings::prism::ml::host::log(Level::Debug, message.as_ref());
}

/// Diagnostic log at the info level.
pub fn log_info(message: impl AsRef<str>) {
    __bindings::prism::ml::host::log(Level::Info, message.as_ref());
}

/// Diagnostic log at the warn level.
pub fn log_warn(message: impl AsRef<str>) {
    __bindings::prism::ml::host::log(Level::Warn, message.as_ref());
}

/// Diagnostic log at the error level.
pub fn log_error(message: impl AsRef<str>) {
    __bindings::prism::ml::host::log(Level::Error, message.as_ref());
}

// ─── Entry points ────────────────────────────────────────────────────────────

thread_local! {
    /// The single plugin instance. Thread safety is not needed: a WASM
    /// instance is single-threaded, and the host serializes calls.
    static INSTANCE: RefCell<Option<Box<dyn ErasedPlugin>>> = const { RefCell::new(None) };
}

/// Object-safe facade over [`MlPlugin`] (the public trait has a `Default`
/// supertrait and therefore cannot be used as `dyn`).
trait ErasedPlugin {
    fn load_model(
        &mut self,
        bytes: Option<&[u8]>,
        config: Option<&str>,
    ) -> Result<ModelInfo, String>;
    fn infer(&mut self, features: &[f32]) -> Result<Vec<f32>, String>;
}

impl<P: MlPlugin> ErasedPlugin for P {
    fn load_model(
        &mut self,
        bytes: Option<&[u8]>,
        config: Option<&str>,
    ) -> Result<ModelInfo, String> {
        P::load_model(self, bytes, config)
    }

    fn infer(&mut self, features: &[f32]) -> Result<Vec<f32>, String> {
        P::infer(self, features)
    }
}

/// Plugin identity. Called by the generated `get-info`.
#[doc(hidden)]
pub fn __get_info<P: MlPlugin>() -> PluginInfo {
    P::info()
}

/// Create the instance lazily and load/replace the model.
#[doc(hidden)]
pub fn __load_model<P: MlPlugin>(
    bytes: Option<Vec<u8>>,
    config: Option<String>,
) -> Result<ModelInfo, String> {
    INSTANCE.with(|cell| {
        let mut slot = cell.borrow_mut();
        let plugin = slot.get_or_insert_with(|| Box::new(P::default()) as Box<dyn ErasedPlugin>);
        plugin.load_model(bytes.as_deref(), config.as_deref())
    })
}

/// One inference call.
#[doc(hidden)]
pub fn __infer<P: MlPlugin>(features: Vec<f32>) -> Result<Vec<f32>, String> {
    INSTANCE.with(|cell| match cell.borrow_mut().as_mut() {
        Some(plugin) => plugin.infer(&features),
        None => Err("load-model was not called before infer".into()),
    })
}

// ─── Entry point export ──────────────────────────────────────────────────────

/// Export the [`MlPlugin`] implementation as the WASM component
/// `prism:ml/ml`.
///
/// Called once in the plugin crate: `export_ml_plugin!(MyModel);`
#[macro_export]
macro_rules! export_ml_plugin {
    ($plugin:ty) => {
        const _: () = {
            // Internal export carrier: the user type must have no naming
            // requirements other than implementing `MlPlugin`.
            struct __PrismMlExport;

            impl $crate::__bindings::exports::prism::ml::ml::Guest for __PrismMlExport {
                fn get_info() -> $crate::PluginInfo {
                    $crate::__get_info::<$plugin>()
                }

                fn load_model(
                    bytes: ::core::option::Option<::std::vec::Vec<u8>>,
                    config: ::core::option::Option<::std::string::String>,
                ) -> ::core::result::Result<$crate::ModelInfo, ::std::string::String> {
                    $crate::__load_model::<$plugin>(bytes, config)
                }

                fn infer(
                    features: ::std::vec::Vec<f32>,
                ) -> ::core::result::Result<::std::vec::Vec<f32>, ::std::string::String> {
                    $crate::__infer::<$plugin>(features)
                }
            }

    $crate::__bindings::export!(__PrismMlExport with_types_in $crate::__bindings);
        };
    };
}
