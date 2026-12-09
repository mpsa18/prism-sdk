//! Example compute WASM plugin on `compute-sdk`: a scalar Kalman
//! filter (random walk model).
//!
//! # Build
//!
//! ```sh
//! cargo build -p compute-plugin-example --target wasm32-wasip2
//! ```
//!
//! Artifact: `target/wasm32-wasip2/debug/compute_plugin_example.wasm`.
//!
//! # Verification
//!
//! An integration test runs the plugin through the real host:
//!
//! ```sh
//! cargo test -p compute-host
//! ```
//!
//! # Algorithm
//!
//! Scalar Kalman filter for the model `x' = x + w`, `z = x + v`:
//! state `x`, variance `p`, process noise `q`, and measurement noise `r` are
//! the block's `q`/`r` parameters. The measurement `z` arrives on input 0; with
//! bad quality the measurement is rejected and the prediction goes to the output
//! (no update).

#![cfg(target_family = "wasm")]

use compute_sdk::{
    BlockCommand, BlockSpec, ComputePlugin, Param, PluginInfo, Quality, ResultFrame, TickFrame,
    export_plugin, log_info, log_warn,
};

/// State snapshot format version (checked in `restore`).
const SNAPSHOT_VERSION: f64 = 2.0;

/// How many consecutive bad measurements count as "sensor lost".
const STALE_AFTER: u32 = 3;

/// Default process noise.
const DEFAULT_Q: f64 = 0.01;

/// Default measurement noise.
const DEFAULT_R: f64 = 0.25;

/// Scalar Kalman filter: state `x`, variance `p`.
struct KalmanFilter {
    q: f64,
    r: f64,
    x: f64,
    p: f64,
    initialized: bool,
    /// Consecutive bad measurements (for the measurement_stale event).
    bad_streak: u32,
    /// The measurement_stale event was active on the previous tick.
    stale_active: bool,
}

impl Default for KalmanFilter {
    fn default() -> Self {
        Self {
            q: DEFAULT_Q,
            r: DEFAULT_R,
            x: 0.0,
            // Variance of the unknown state before the first measurement.
            p: 1.0,
            initialized: false,
            bad_streak: 0,
            stale_active: false,
        }
    }
}

impl KalmanFilter {
    /// Reset the estimate: the filter state itself, not the parameters.
    fn reset(&mut self) {
        self.x = 0.0;
        self.p = 1.0;
        self.initialized = false;
        self.bad_streak = 0;
        self.stale_active = false;
    }
}

impl ComputePlugin for KalmanFilter {
    /// Example identity: the plugin crate's name and version, not the SDK's.
    fn info() -> PluginInfo {
        PluginInfo {
            name: env!("CARGO_PKG_NAME").into(),
            version: env!("CARGO_PKG_VERSION").into(),
            abi: compute_sdk::ABI.into(),
            max_blocks: 0,
        }
    }

    fn configure(&mut self, spec: &BlockSpec) -> Result<(), String> {
        // spec.config is the plugin's free-form configuration (usually JSON); the
        // filter has no settings besides q/r, so it is ignored.
        let q = param(&spec.params, "q").unwrap_or(DEFAULT_Q);
        let r = param(&spec.params, "r").unwrap_or(DEFAULT_R);
        validate(q, r)?;
        self.q = q;
        self.r = r;
        self.reset();
        Ok(())
    }

    fn apply_config(&mut self, spec: &BlockSpec) -> Result<(), String> {
        // The estimate is kept: only the noise parameters change.
        let q = param(&spec.params, "q").unwrap_or(self.q);
        let r = param(&spec.params, "r").unwrap_or(self.r);
        validate(q, r)?;
        self.q = q;
        self.r = r;
        Ok(())
    }

    fn tick(&mut self, frame: &TickFrame) -> ResultFrame {
        let z = frame.input(0);
        let quality = frame.input_quality(0);
        let valid = quality == Quality::Good && z.is_finite();

        if !self.initialized && valid {
            // The first good measurement initializes the filter.
            self.x = z;
            self.p = 1.0;
            self.initialized = true;
        }

        // Predict: uncertainty grows by the process noise.
        self.p += self.q;

        let mut message = None;
        if valid {
            self.bad_streak = 0;
            // Update: scalar Kalman filter.
            let k = self.p / (self.p + self.r);
            self.x += k * (z - self.x);
            self.p *= 1.0 - k;
        } else {
            // Bad measurement: emit the prediction without correction.
            self.bad_streak = self.bad_streak.saturating_add(1);
            message = Some("measurement rejected: bad quality");
        }

        let mut output = ResultFrame::new(frame.block_id).with_output(self.x);
        if let Some(message) = message {
            output = output.with_message(message);
        }
        // Level event: active while measurements are bad; the host turns
        // transitions into raise/clear alarms on the bound tag.
        let stale = self.bad_streak >= STALE_AFTER;
        if stale {
            output = output.with_event("measurement_stale", true, f64::from(self.bad_streak));
            self.stale_active = true;
        } else if self.stale_active {
            output = output.with_event("measurement_stale", false, 0.0);
            self.stale_active = false;
        }
        output
    }

    fn command(&mut self, cmd: &BlockCommand) {
        match cmd.name.as_str() {
            "set_estimate" => {
                if let Some(value) = cmd.value.filter(|v| v.is_finite()) {
                    self.x = value;
                    self.p = self.r;
                    self.initialized = true;
                    self.bad_streak = 0;
                    log_info(format!("set_estimate: {value}"));
                }
            }
            "reset" => {
                self.reset();
                log_info("reset");
            }
            "set_q" => {
                if let Some(value) = cmd.value.filter(|v| v.is_finite() && *v >= 0.0) {
                    self.q = value;
                    log_info(format!("set_q: {value}"));
                }
            }
            "set_r" => {
                if let Some(value) = cmd.value.filter(|v| v.is_finite() && *v > 0.0) {
                    self.r = value;
                    log_info(format!("set_r: {value}"));
                }
            }
            other => log_warn(format!("unknown command: {other}")),
        }
    }

    fn snapshot(&self) -> Vec<f64> {
        vec![
            SNAPSHOT_VERSION,
            self.x,
            self.p,
            self.q,
            self.r,
            if self.initialized { 1.0 } else { 0.0 },
            f64::from(self.bad_streak),
            if self.stale_active { 1.0 } else { 0.0 },
        ]
    }

    fn restore(&mut self, state: &[f64]) -> bool {
        if state.len() != 8
            || state[0] != SNAPSHOT_VERSION
            || !state.iter().all(|value| value.is_finite())
        {
            return false;
        }
        self.x = state[1];
        self.p = state[2];
        self.q = state[3];
        self.r = state[4];
        self.initialized = state[5] != 0.0;
        self.bad_streak = state[6].max(0.0) as u32;
        self.stale_active = state[7] != 0.0;
        true
    }
}

/// Parameter value by name.
fn param(params: &[Param], name: &str) -> Option<f64> {
    params
        .iter()
        .rev()
        .find(|param| param.name == name)
        .map(|param| param.value)
}

/// Noise parameters: `q >= 0`, `r > 0`, both finite.
fn validate(q: f64, r: f64) -> Result<(), String> {
    if !q.is_finite() || q < 0.0 {
        return Err(format!("q must be finite and >= 0, got {q}"));
    }
    if !r.is_finite() || r <= 0.0 {
        return Err(format!("r must be finite and > 0, got {r}"));
    }
    Ok(())
}

export_plugin!(KalmanFilter);
