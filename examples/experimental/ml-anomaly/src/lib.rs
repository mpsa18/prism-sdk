//! Example ML WASM plugin on `ml-sdk`: a Tract-based ONNX model runner with
//! fault-injection hooks for commissioning drills.
//!
//! # Build
//!
//! ```sh
//! cargo build -p ml-plugin-example --target wasm32-wasip2
//! ```
//!
//! Artifact: `target/wasm32-wasip2/debug/ml_plugin_example.wasm`.
//!
//! # Verification
//!
//! Integration tests run the plugin through the real host
//! (`cargo test -p ml-host`); the ONNX fixture lives in `models/`.
//!
//! # Semantics
//!
//! The plugin is a generic model runner: `load-model` compiles the ONNX bytes
//! with Tract **inside the Wasm guest** (pure Rust, no host inference
//! runtime), `infer` reshapes the feature vector to the model input shape,
//! runs one forward pass and returns the flattened outputs. The model stays a
//! separate artifact owned by the host platform (`config/03_wasm/ml/`), so it
//! can be versioned, hot-swapped and rolled back without rebuilding the
//! plugin.
//!
//! # Fault injection (acceptance drills)
//!
//! `load-model` accepts a JSON config with a `simulate` object, used by the
//! platform tests to verify that a crashed or hung model never takes the
//! platform down:
//!
//! ```json
//! {"simulate": {"hang_ms": 5000, "trap": true, "error": "model exploded"}}
//! ```
//!
//! - `hang_ms` - busy-loop for that long inside `infer` (watchdog timeout);
//! - `trap` - panic inside `infer` (wasm trap);
//! - `error` - return the string as an ABI error.

#![cfg(target_family = "wasm")]

use ml_sdk::{MlPlugin, ModelInfo, export_ml_plugin, log_info, log_warn};
use serde::Deserialize;
use tract_onnx::prelude::*;

/// Fault-injection knobs (commissioning drills only; see the module docs).
#[derive(Debug, Default, Deserialize)]
struct Simulate {
    #[serde(default)]
    hang_ms: u64,
    #[serde(default)]
    trap: bool,
    #[serde(default)]
    error: Option<String>,
}

/// Free-form `load-model` config.
#[derive(Debug, Default, Deserialize)]
struct LoadConfig {
    #[serde(default)]
    simulate: Simulate,
}

/// Type-erased forward pass of the compiled model.
type Run = Box<dyn Fn(&[f32]) -> Result<Vec<f32>, String>>;

#[derive(Default)]
struct OnnxRunner {
    run: Option<Run>,
    /// Model input shape (flattened feature vector is reshaped to it).
    input_shape: Vec<usize>,
    input_size: u32,
    output_size: u32,
    simulate: Simulate,
}

impl OnnxRunner {
    fn compile(bytes: &[u8]) -> Result<(Run, Vec<usize>, u32, u32), String> {
        let model = tract_onnx::onnx()
            .model_for_read(&mut std::io::Cursor::new(bytes))
            .map_err(|e| format!("ONNX parse error: {e}"))?
            .into_optimized()
            .map_err(|e| format!("ONNX optimize error: {e}"))?;

        // The plugin works on flat feature vectors: the model shape defines
        // the expected size, the host config must match it.
        let input_shape: Vec<usize> = model
            .input_fact(0)
            .map_err(|e| format!("model has no input 0: {e}"))?
            .shape
            .as_concrete()
            .map(|dims| dims.iter().copied().collect())
            .unwrap_or_default();
        if input_shape.is_empty() {
            return Err("model input shape is not concrete (dynamic dims unsupported)".into());
        }
        let output_shape: Vec<usize> = model
            .output_fact(0)
            .map_err(|e| format!("model has no output 0: {e}"))?
            .shape
            .as_concrete()
            .map(|dims| dims.iter().copied().collect())
            .unwrap_or_default();
        if output_shape.is_empty() {
            return Err("model output shape is not concrete (dynamic dims unsupported)".into());
        }

        let input_size: u32 = input_shape.iter().product::<usize>() as u32;
        let output_size: u32 = output_shape.iter().product::<usize>() as u32;
        let runnable = model
            .into_runnable()
            .map_err(|e| format!("ONNX plan error: {e}"))?;

        let shape = input_shape.clone();
        let run: Run = Box::new(move |features: &[f32]| -> Result<Vec<f32>, String> {
            let input =
                Tensor::from_shape(&shape, features).map_err(|e| format!("input tensor: {e}"))?;
            let outputs = runnable
                .run(tvec!(input.into_tvalue()))
                .map_err(|e| format!("inference failed: {e}"))?;
            let view = outputs
                .first()
                .ok_or("model returned no outputs")?
                .to_plain_array_view::<f32>()
                .map_err(|e| format!("output tensor is not f32: {e}"))?;
            Ok(view.iter().copied().collect())
        });
        Ok((run, input_shape, input_size, output_size))
    }
}

impl MlPlugin for OnnxRunner {
    fn info() -> ml_sdk::PluginInfo {
        ml_sdk::PluginInfo {
            name: env!("CARGO_PKG_NAME").into(),
            version: env!("CARGO_PKG_VERSION").into(),
            abi: ml_sdk::ABI.into(),
        }
    }

    fn load_model(
        &mut self,
        bytes: Option<&[u8]>,
        config: Option<&str>,
    ) -> Result<ModelInfo, String> {
        // Parse the config first: invalid config must not unload the current
        // model (atomic swap contract).
        let parsed: LoadConfig = match config {
            Some(text) if !text.trim().is_empty() => {
                serde_json::from_str(text).map_err(|e| format!("bad load-model config: {e}"))?
            }
            _ => LoadConfig::default(),
        };
        let bytes = bytes.ok_or("no model bytes and no embedded model in this plugin")?;
        let (run, input_shape, input_size, output_size) = Self::compile(bytes)?;

        // Success: swap everything at once.
        self.run = Some(run);
        self.input_shape = input_shape;
        self.input_size = input_size;
        self.output_size = output_size;
        self.simulate = parsed.simulate;
        log_info(format!(
            "model compiled: input {:?} ({input_size}), output {output_size}",
            self.input_shape
        ));
        Ok(ModelInfo {
            input_size,
            output_size,
            details: Some(format!(
                "tract-onnx {} (shape {:?})",
                env!("CARGO_PKG_VERSION"),
                self.input_shape
            )),
        })
    }

    fn infer(&mut self, features: &[f32]) -> Result<Vec<f32>, String> {
        if self.simulate.hang_ms > 0 {
            let deadline =
                std::time::Instant::now() + std::time::Duration::from_millis(self.simulate.hang_ms);
            while std::time::Instant::now() < deadline {
                std::hint::spin_loop();
            }
        }
        if let Some(message) = &self.simulate.error {
            return Err(message.clone());
        }
        if self.simulate.trap {
            panic!("simulated model trap");
        }
        let run = self
            .run
            .as_ref()
            .ok_or("no model loaded: call load-model with ONNX bytes first")?;
        let outputs = run(features)?;
        if outputs.len() != self.output_size as usize {
            log_warn(format!(
                "model returned {} values, declared {}",
                outputs.len(),
                self.output_size
            ));
        }
        Ok(outputs)
    }
}

export_ml_plugin!(OnnxRunner);
