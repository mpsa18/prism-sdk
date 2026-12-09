# Test models

Generated reference models (`y = W·x + b`, 4 inputs, 1 output, MatMul + Add,
opset 13) used by the `ml-host` and `prism` integration tests:

- `linear.onnx` - `w = [1, 2, 3, 4]`, `b = 0.5`; score for
  `[1, 2, 3, 4]` is `30.5` (the main fixture);
- `linear_last.onnx` - `w = [0, 0, 0, 1]`, `b = 0`; score is the newest
  sample of the window (used by the model hot-swap test).

They are generated, not hand-edited: the encoder lives in
`crates/ml-host/tests/onnx_support/mod.rs`, and the `onnx_fixture` test
rewrites the files whenever the encoding or the weights change. To regenerate:

```sh
cargo test -p ml-host --test onnx_fixture
```
