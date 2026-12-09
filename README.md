# Prism SDK

WebAssembly ABI contracts and Rust SDK crates for Prism plugins.

Prism runs plugins as sandboxed WebAssembly components (Wasmtime, Component
Model). A plugin implements one WIT world; the host owns ports, sockets, files,
the tag registry and licensing. This repository publishes the contracts and the
thin Rust bindings used by plugin authors.

## Contracts

| Contract | Version | Status | WIT |
|---|---|---|---|
| `prism:compute` | 0.2 | stable | `crates/compute-wit/wit/compute.wit` |
| `prism:device` | 0.1 | stable | `crates/device-wit/wit/device.wit` |
| `prism:report` | 0.1 | stable | `crates/report-wit/wit/report.wit` |
| `prism:ml` | 0.1 | **experimental** | `experimental/ml-wit/wit/ml.wit` |

The stable contracts follow semantic versioning: the major version changes on
breaking signature changes, the minor on compatible additions. The host checks
`get-info().abi` exactly.

`prism:ml` is experimental. Its ABI may change in a minor release; it is kept
out of the stable section so the rest of the SDK can evolve predictably.

## Layout

```text
crates/
  compute-wit/  compute-sdk/     # compute plugins: pure math, no tag access
  device-wit/   device-sdk/      # device drivers: host owns the serial port
  report-wit/   report-sdk/      # report renderers: bytes out, no side effects
experimental/
  ml-wit/       ml-sdk/          # ML inference (experimental)
examples/
  compute-passthrough/           # scalar Kalman filter on compute-sdk
  device-counter/                # minimal device driver
  report-xlsx/                   # XLSX renderer
  experimental/ml-anomaly/       # Tract/ONNX model runner
```

## Build

```sh
rustup target add wasm32-wasip2
cargo check --workspace
cargo build --workspace --target wasm32-wasip2 --release
```

Every SDK crate is empty on native targets (`#![cfg(target_family = "wasm")]`),
so `cargo check --workspace` does not need a WASM toolchain.

To use an SDK crate from a plugin project, add a path or git dependency:

```toml
[dependencies]
compute-sdk = { git = "https://github.com/mpsa18/prism-sdk", package = "compute-sdk" }
```

## Examples

Each example is a standalone crate with `[lib] crate-type = ["cdylib"]`:

- `examples/compute-passthrough` — scalar Kalman filter;
- `examples/device-counter` — minimal poll loop and tag update;
- `examples/report-xlsx` — a small OOXML report renderer;
- `examples/experimental/ml-anomaly` — ONNX model runner with fault injection.

## Source of truth

The contracts are mirrored from the Prism core. Changes land in the core first
and are synced here at release time; the copies must stay identical to the
`*-wit` and `*-sdk` crates in the Prism tree.

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT license ([LICENSE-MIT](LICENSE-MIT))

at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted
for inclusion in this repository by you, as defined in the Apache-2.0 license,
shall be dual licensed as above, without any additional terms or conditions.
