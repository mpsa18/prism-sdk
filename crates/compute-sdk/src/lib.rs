//! Rust SDK for universal Prism compute WASM plugins
//! (ABI `prism:compute@0.1`).
//!
//! A plugin is "pure math" in a sandbox: filters, observers, FFT,
//! soft-sensors, MPC, etc. The host sends inputs and parameters in `tick`
//! frames, the plugin returns outputs; the only side effect is a
//! diagnostic log ([`log_info`] and related functions).
//!
//! A plugin describes a single type implementing [`ComputePlugin`]: the host
//! creates one instance of this type per block (`block-id`). Entry points
//! (`get-info`/`configure`/`tick`/...) are exported by the
//! [`export_plugin!`] macro.
//!
//! Minimal plugin:
//!
//! ```ignore
//! use compute_sdk::{export_plugin, BlockSpec, ComputePlugin, ResultFrame, TickFrame};
//!
//! #[derive(Default)]
//! struct PassThrough;
//!
//! impl ComputePlugin for PassThrough {
//!     fn configure(&mut self, _spec: &BlockSpec) -> Result<(), String> {
//!         Ok(())
//!     }
//!
//!     fn tick(&mut self, frame: &TickFrame) -> ResultFrame {
//!         ResultFrame::new(frame.block_id).with_output(frame.input(0))
//!     }
//! }
//!
//! export_plugin!(PassThrough);
//! ```
//!
//! The crate is built for WASM only: on native platforms it is empty so that
//! `cargo check` across the workspace does not require a wasm environment.

#![cfg(target_family = "wasm")]

pub mod __bindings {
    wit_bindgen::generate!({
        world: "compute-plugin",
        path: "../compute-wit/wit",
        // The `export!` macro is invoked from the plugin crate (via `export_plugin!`),
        // so it must be visible outside compute-sdk.
        pub_export_macro: true,
    });
}

use std::cell::RefCell;

pub use __bindings::prism::compute::host::Level;
pub use __bindings::prism::compute::types::{
    BlockCommand, BlockEvent, BlockSpec, ChannelValue, ConfigError, Param, PluginInfo, Quality,
    ResultFrame, TickFrame,
};

/// ABI version implemented by plugins built with this SDK.
pub const ABI: &str = "0.2";

/// ABI marker for a separately licensed product (e.g. `prism-adrc`).
///
/// Use it in [`ComputePlugin::info`] instead of [`ABI`] when the artifact must
/// not run on hosts that predate plugin licensing: older hosts accept only
/// `0.2` and reject the artifact with an ABI mismatch, while current hosts
/// accept both.
pub const LICENSED_ABI: &str = "0.2.1";

/// One object per block. The host creates one instance per `block-id`.
pub trait ComputePlugin: Default + 'static {
    /// Plugin identity.
    ///
    /// The default implementation lives in the SDK crate, so `env!` here
    /// resolves to `compute-sdk`; override this method so the identity
    /// reflects your crate (see `crates/compute-plugin-example`).
    fn info() -> PluginInfo {
        PluginInfo {
            name: env!("CARGO_PKG_NAME").into(),
            version: env!("CARGO_PKG_VERSION").into(),
            abi: ABI.into(),
            max_blocks: 0,
        }
    }

    /// Initial block configuration (required). An error rejects the entire
    /// set of specs; the old block set is left untouched.
    fn configure(&mut self, spec: &BlockSpec) -> Result<(), String>;

    /// In-place application of a changed configuration without recreating the
    /// block. By default - a "not implemented" error (the host logs a config-error).
    fn apply_config(&mut self, _spec: &BlockSpec) -> Result<(), String> {
        Err("apply_config is not implemented by this plugin".into())
    }

    /// Block tick (required).
    fn tick(&mut self, frame: &TickFrame) -> ResultFrame;

    /// Command to the block (operator/SCADA/MPC - the host config defines the
    /// sources). The command result is visible on the next tick.
    fn command(&mut self, _cmd: &BlockCommand) {}

    /// State snapshot for hot-reload (empty - no state is carried over).
    fn snapshot(&self) -> Vec<f64> {
        Vec::new()
    }

    /// State restore; false - the snapshot is incompatible.
    fn restore(&mut self, state: &[f64]) -> bool {
        state.is_empty()
    }
}

/// Object-safe facade over [`ComputePlugin`] for storing instances: the
/// public trait cannot be used as `dyn` due to the `Default`
/// supertrait (`Default: Sized`), so `INSTANCES` holds "erasing" wrappers.
trait ErasedPlugin {
    fn configure(&mut self, spec: &BlockSpec) -> Result<(), String>;
    fn apply_config(&mut self, spec: &BlockSpec) -> Result<(), String>;
    fn tick(&mut self, frame: &TickFrame) -> ResultFrame;
    fn command(&mut self, cmd: &BlockCommand);
    fn snapshot(&self) -> Vec<f64>;
    fn restore(&mut self, state: &[f64]) -> bool;
}

impl<P: ComputePlugin> ErasedPlugin for P {
    fn configure(&mut self, spec: &BlockSpec) -> Result<(), String> {
        <P as ComputePlugin>::configure(self, spec)
    }

    fn apply_config(&mut self, spec: &BlockSpec) -> Result<(), String> {
        <P as ComputePlugin>::apply_config(self, spec)
    }

    fn tick(&mut self, frame: &TickFrame) -> ResultFrame {
        <P as ComputePlugin>::tick(self, frame)
    }

    fn command(&mut self, cmd: &BlockCommand) {
        <P as ComputePlugin>::command(self, cmd);
    }

    fn snapshot(&self) -> Vec<f64> {
        <P as ComputePlugin>::snapshot(self)
    }

    fn restore(&mut self, state: &[f64]) -> bool {
        <P as ComputePlugin>::restore(self, state)
    }
}

// ─── ResultFrame ergonomics ──────────────────────────────────────────────────

impl ResultFrame {
    /// Frame: no outputs, write allowed, no message and no events.
    pub fn new(block_id: u32) -> Self {
        Self {
            block_id,
            outputs: Vec::new(),
            skip_write: false,
            message: None,
            events: Vec::new(),
        }
    }

    /// Add a single output value.
    pub fn with_output(mut self, value: f64) -> Self {
        self.outputs.push(value);
        self
    }

    /// Add output values in binding order.
    pub fn with_outputs(mut self, values: impl IntoIterator<Item = f64>) -> Self {
        self.outputs.extend(values);
        self
    }

    /// Forbid/allow the host to write outputs on this tick.
    pub fn skip_write(mut self, skip: bool) -> Self {
        self.skip_write = skip;
        self
    }

    /// Attach a diagnostic message.
    pub fn with_message(mut self, message: impl Into<String>) -> Self {
        self.message = Some(message.into());
        self
    }

    /// Add a level event: `active = true` - active now,
    /// `false` - cleared. The plugin sends active events on every tick
    /// while they persist (see `block-event` in the ABI).
    pub fn with_event(mut self, code: impl Into<String>, active: bool, value: f64) -> Self {
        self.events.push(BlockEvent {
            code: code.into(),
            active,
            value,
        });
        self
    }

    /// Hold frame: outputs are not written to the host, diagnostics included.
    pub fn hold(block_id: u32, message: &str) -> Self {
        Self::new(block_id).skip_write(true).with_message(message)
    }
}

// ─── TickFrame ergonomics ────────────────────────────────────────────────────

impl TickFrame {
    /// Input value by index; `NaN` if the channel is missing.
    pub fn input(&self, index: usize) -> f64 {
        self.inputs
            .get(index)
            .map(|channel| channel.value)
            .unwrap_or(f64::NAN)
    }

    /// Input quality by index; `Bad` if the channel is missing.
    pub fn input_quality(&self, index: usize) -> Quality {
        self.inputs
            .get(index)
            .map(|channel| channel.quality)
            .unwrap_or(Quality::Bad)
    }

    /// Input timestamp by index; 0 if the channel is missing.
    pub fn input_timestamp_ms(&self, index: usize) -> u64 {
        self.inputs
            .get(index)
            .map(|channel| channel.timestamp_ms)
            .unwrap_or(0)
    }

    /// Parameter value by name (the last occurrence wins).
    pub fn param(&self, name: &str) -> Option<f64> {
        self.params
            .iter()
            .rev()
            .find(|param| param.name == name)
            .map(|param| param.value)
    }
}

// ─── Logging (the only side effect of a plugin) ─────────────────────────────

/// Diagnostic log at the debug level.
pub fn log_debug(message: impl AsRef<str>) {
    __bindings::prism::compute::host::log(Level::Debug, message.as_ref());
}

/// Diagnostic log at the info level.
pub fn log_info(message: impl AsRef<str>) {
    __bindings::prism::compute::host::log(Level::Info, message.as_ref());
}

/// Diagnostic log at the warn level.
pub fn log_warn(message: impl AsRef<str>) {
    __bindings::prism::compute::host::log(Level::Warn, message.as_ref());
}

/// Diagnostic log at the error level.
pub fn log_error(message: impl AsRef<str>) {
    __bindings::prism::compute::host::log(Level::Error, message.as_ref());
}

// ─── Block instance manager ──────────────────────────────────────────────────

thread_local! {
    /// Plugin instance blocks. Thread safety is not needed: a WASM instance
    /// is single-threaded, and the host serializes calls.
    static INSTANCES: RefCell<Vec<(u32, Box<dyn ErasedPlugin>)>> =
        const { RefCell::new(Vec::new()) };
}

/// Plugin identity. Called by the generated `get-info`.
#[doc(hidden)]
pub fn __get_info<P: ComputePlugin>() -> PluginInfo {
    P::info()
}

/// Initial configuration: atomically create blocks for all specs.
/// On error, already created blocks are discarded; old ones are untouched.
#[doc(hidden)]
pub fn __configure<P: ComputePlugin>(specs: Vec<BlockSpec>) -> Result<(), ConfigError> {
    let mut instances: Vec<(u32, Box<dyn ErasedPlugin>)> = Vec::with_capacity(specs.len());
    for spec in specs {
        let block_id = spec.block_id;
        if instances.iter().any(|(id, _)| *id == block_id) {
            return Err(ConfigError {
                block_id: Some(block_id),
                message: "duplicate block id".into(),
            });
        }
        let mut plugin: Box<dyn ErasedPlugin> = Box::new(P::default());
        plugin.configure(&spec).map_err(|message| ConfigError {
            block_id: Some(block_id),
            message,
        })?;
        instances.push((block_id, plugin));
    }
    INSTANCES.with(|cell| *cell.borrow_mut() = instances);
    Ok(())
}

/// Apply a changed configuration: existing blocks receive
/// `apply_config`, new ones are created via `configure`. Errors are collected into a Vec.
#[doc(hidden)]
pub fn __apply_config<P: ComputePlugin>(specs: Vec<BlockSpec>) -> Vec<ConfigError> {
    let mut errors = Vec::new();
    INSTANCES.with(|cell| {
        let instances = &mut *cell.borrow_mut();
        for spec in specs {
            let block_id = spec.block_id;
            match instances.iter_mut().find(|(id, _)| *id == block_id) {
                Some((_, plugin)) => {
                    if let Err(message) = plugin.apply_config(&spec) {
                        errors.push(ConfigError {
                            block_id: Some(block_id),
                            message,
                        });
                    }
                }
                None => {
                    let mut plugin: Box<dyn ErasedPlugin> = Box::new(P::default());
                    match plugin.configure(&spec) {
                        Ok(()) => instances.push((block_id, plugin)),
                        Err(message) => errors.push(ConfigError {
                            block_id: Some(block_id),
                            message,
                        }),
                    }
                }
            }
        }
    });
    errors
}

/// Remove blocks by identifiers.
#[doc(hidden)]
pub fn __remove_blocks<P: ComputePlugin>(ids: Vec<u32>) {
    INSTANCES.with(|cell| cell.borrow_mut().retain(|(id, _)| !ids.contains(id)));
}

/// Batch tick: find the block by `block-id` and call [`ComputePlugin::tick`].
/// An unknown block gets a frame with `skip_write` and diagnostics.
#[doc(hidden)]
pub fn __tick<P: ComputePlugin>(frames: Vec<TickFrame>) -> Vec<ResultFrame> {
    INSTANCES.with(|cell| {
        let instances = &mut *cell.borrow_mut();
        frames
            .into_iter()
            .map(|frame| {
                let block_id = frame.block_id;
                match instances.iter_mut().find(|(id, _)| *id == block_id) {
                    Some((_, plugin)) => {
                        let mut output = plugin.tick(&frame);
                        // The plugin must not substitute the block id.
                        output.block_id = block_id;
                        output
                    }
                    None => ResultFrame::new(block_id)
                        .skip_write(true)
                        .with_message("unknown block id"),
                }
            })
            .collect()
    })
}

/// Send a command to the block; the result is visible on the next tick.
#[doc(hidden)]
pub fn __command<P: ComputePlugin>(block_id: u32, cmd: BlockCommand) {
    INSTANCES.with(|cell| {
        if let Some((_, plugin)) = cell.borrow_mut().iter_mut().find(|(id, _)| *id == block_id) {
            plugin.command(&cmd);
        }
    });
}

/// Block state snapshot (for hot-reload); `None` - no such block.
#[doc(hidden)]
pub fn __snapshot<P: ComputePlugin>(block_id: u32) -> Option<Vec<f64>> {
    INSTANCES.with(|cell| {
        cell.borrow()
            .iter()
            .find(|(id, _)| *id == block_id)
            .map(|(_, plugin)| plugin.snapshot())
    })
}

/// Restore block state; false - no such block or the snapshot is incompatible.
#[doc(hidden)]
pub fn __restore<P: ComputePlugin>(block_id: u32, state: Vec<f64>) -> bool {
    INSTANCES.with(
        |cell| match cell.borrow_mut().iter_mut().find(|(id, _)| *id == block_id) {
            Some((_, plugin)) => plugin.restore(&state),
            None => false,
        },
    )
}

// ─── Entry point export ──────────────────────────────────────────────────────

/// Export the [`ComputePlugin`] implementation as the WASM component
/// `prism:compute/compute`.
///
/// Called once in the plugin crate:
///
/// ```ignore
/// # use compute_sdk::{export_plugin, BlockSpec, ComputePlugin, ResultFrame, TickFrame};
/// # #[derive(Default)] struct PassThrough;
/// # impl ComputePlugin for PassThrough {
/// #     fn configure(&mut self, _spec: &BlockSpec) -> Result<(), String> { Ok(()) }
/// #     fn tick(&mut self, frame: &TickFrame) -> ResultFrame {
/// #         ResultFrame::new(frame.block_id).with_output(frame.input(0))
/// #     }
/// # }
/// export_plugin!(PassThrough);
/// ```
#[macro_export]
macro_rules! export_plugin {
    ($plugin:ty) => {
        const _: () = {
            // Internal export carrier: the user type must have no naming
            // requirements other than implementing `ComputePlugin`.
            struct __PrismComputeExport;

            impl $crate::__bindings::exports::prism::compute::compute::Guest
                for __PrismComputeExport
            {
                fn get_info() -> $crate::PluginInfo {
                    $crate::__get_info::<$plugin>()
                }

                fn configure(
                    specs: ::std::vec::Vec<$crate::BlockSpec>,
                ) -> ::core::result::Result<(), $crate::ConfigError> {
                    $crate::__configure::<$plugin>(specs)
                }

                fn apply_config(
                    specs: ::std::vec::Vec<$crate::BlockSpec>,
                ) -> ::std::vec::Vec<$crate::ConfigError> {
                    $crate::__apply_config::<$plugin>(specs)
                }

                fn remove_blocks(ids: ::std::vec::Vec<u32>) {
                    $crate::__remove_blocks::<$plugin>(ids)
                }

                fn tick(
                    frames: ::std::vec::Vec<$crate::TickFrame>,
                ) -> ::std::vec::Vec<$crate::ResultFrame> {
                    $crate::__tick::<$plugin>(frames)
                }

                fn command(block_id: u32, cmd: $crate::BlockCommand) {
                    $crate::__command::<$plugin>(block_id, cmd)
                }

                fn snapshot(block_id: u32) -> ::core::option::Option<::std::vec::Vec<f64>> {
                    $crate::__snapshot::<$plugin>(block_id)
                }

                fn restore(block_id: u32, state: ::std::vec::Vec<f64>) -> bool {
                    $crate::__restore::<$plugin>(block_id, state)
                }
            }

            $crate::__bindings::export!(__PrismComputeExport with_types_in $crate::__bindings);
        };
    };
}
