# Development

## Layout

```
src/
  engine/        core: config, plugin registry, pipes, priority switching
  main/          CLI binary (`lightoros_main -c config.json [-p plugin_dir]`)
  jni/           Android bridge (only built for target_os = "android")
  plugins/base/  plugin interface shared by engine and plugins
  plugins/{input,output,transform}/...   one cdylib per plugin
  plugins/input/grabber/screen/kde/protocols/   KWin screencast protocol (from plasma-wayland-protocols, LGPL-2.1-or-later)
config/          example configurations
```

## Build and test

```
cd src
cargo build                        # binary and plugins end up in target/debug
cargo test
cargo build -p lightoros_input_grabber_screen_kde   # desktop plugin, needs libpipewire-0.3-dev and clang
target/debug/lightoros_main -c ../config/config_effects.json
```

The engine loads plugins from the executable's folder unless `-p` is given.
Commands on stdin: `stop`, `start`.

## Engine

- At start the plugin folder is scanned once. Every `liblightoros_{input,output,transform}_*` library
  is loaded, its `LIGHTOROS_API_VERSION` is checked, then `info()` is called.
  Libraries with another API version are skipped with a message.
- All pipes are created from the config before any thread starts.
- Each input pipe runs in its own thread: `get()` → transformations → engine.
- The engine thread forwards frames of the input with the highest priority. A lower priority input takes
  over after `max_input_inactivity_period` ms without frames from the current one.
- Each output pipe runs in its own thread: transformations → `send()`.
  Output queues hold one frame, a busy output drops frames.
- After a plugin error the pipe pauses for 5 s.
- `stop` sets a shared flag: input pipes and the engine thread end, output pipes end when their queue closes.

## Plugin interface

Plugins and engine must be built with the same compiler from this workspace: the interface uses Rust types
(`Box<dyn Trait>`, `serde_json::Value`), not a C ABI. `API_VERSION` in `plugins/base` is bumped on every
incompatible change.

A plugin is a `cdylib` depending on `lightoros_plugin_base` with the feature of its kind
(`input`, `output`, `transform`) and exporting its symbols with `export_plugin!`:

```rust
use lightoros_plugin_base::transform::{CreateTransformPluginResult, PluginTransformTrait};
use lightoros_plugin_base::*;
use serde::Deserialize;

const NAME: &str = "ConvertDimTransform"; // "kind" in the config

#[derive(Deserialize)]
struct Config { brightness: u8 }

struct ConvertDimTransform { config: Config }

impl ConvertDimTransform {
    fn create(config: &serde_json::Value) -> CreateTransformPluginResult {
        let config = plugin_config_or_return!(config.clone()); // deserializes into `Config`
        Ok(Box::new(ConvertDimTransform { config }))
    }
}

impl PluginTransformTrait for ConvertDimTransform {
    fn transform(&self, frame: &Frame) -> PluginResult<Frame> { /* ... */ }
}

impl std::fmt::Display for ConvertDimTransform { /* NAME */ }

export_plugin!(transform, NAME, ConvertDimTransform::create);
```

Rules:

- `Frame` is `rgb` + `width` + `height`, `Frame::image` checks that the sizes match, `Frame::strip` is a
  frame with height 1. Images are stored row by row, origin top left.
- `PluginInputTrait::get` returns `Ok(None)` when no frame is available and must return within about
  `POLL_TIMEOUT` (500 ms), otherwise the pipe cannot be stopped. Use read timeouts or `poll` for blocking IO.
- `PluginOutputTrait::send` must not block forever either; drop the frame and return an error instead.
- Return errors instead of panicking. Validate config values in `create`.
- A plugin that starts threads must end them in `Drop`, before its library is unloaded.
- `tpm2_frame` in the base crate encodes a TPM2 data frame.

Each plugin has a `tests/integration_test.rs` that loads the built library the same way the engine does,
and a `description.adoc` with its config that is included in the user documentation (`doc/lightoros.adoc`).
