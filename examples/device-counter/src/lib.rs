//! Minimal device plugin: a synthetic counter.
//!
//! It shows the whole device contract: the host opens the serial port, calls
//! `configure` once and then `poll` on every device cycle.

#![cfg(target_family = "wasm")]

use device_sdk::{DevicePlugin, PluginInfo, TagUpdate, export_plugin, tag_value};

#[derive(Default)]
struct Counter {
    value: f64,
}

impl DevicePlugin for Counter {
    fn info() -> PluginInfo {
        PluginInfo {
            name: env!("CARGO_PKG_NAME").into(),
            version: env!("CARGO_PKG_VERSION").into(),
            abi: device_sdk::ABI.into(),
        }
    }

    fn configure(&mut self, _config: &str) -> Result<(), String> {
        Ok(())
    }

    fn poll(&mut self) -> Result<Vec<TagUpdate>, String> {
        self.value += 1.0;
        Ok(vec![tag_value("count", self.value)])
    }
}

export_plugin!(Counter);
