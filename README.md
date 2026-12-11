# lightoros

LED engine written in Rust. It reads color data from inputs (screen grabbers, effects, files),
runs it through transformations and sends it to LED controllers, e.g. for an ambilight behind a display.

Status: alpha. The engine and plugins work and are tested, there are no prebuilt releases yet.

## How it works

A JSON config defines **input pipes** and **output pipes**. Each pipe is a chain of plugins:
one input or output plugin plus any number of transformations.
The engine forwards frames from the active input with the highest `priority` to all outputs.
A lower priority input takes over after `max_input_inactivity_period` ms without frames.

Every plugin is a separate shared library, loaded at start from the executable's folder.

## Plugins

| Kind | Description |
|------|-------------|
| **Input** | |
| `X11ScreenGrabberInput` | X11 screen grabber |
| `KdeScreenGrabberInput` | KDE Plasma Wayland screen grabber (PipeWire) |
| `FramebufferScreenGrabberInput` | Linux framebuffer grabber |
| `OsxScreenGrabberInput` | macOS screen grabber |
| `RemoteScreenTcpGrabberInput` | Remote grabber over TCP |
| `RemoteScreenUnixSocketGrabberInput` | Remote grabber over a Unix socket |
| `RemoteScreenPipeGrabberInput` | Remote grabber over a named pipe |
| `LuaExtraInput` | Effects written in Lua |
| `FilesystemInputTPM2` | Plays TPM2 files |
| **Output** | |
| `SerialOutputTPM2` | TPM2 over a serial port |
| `NetUdpOutputTPM2` | TPM2 over UDP |
| `FilesystemPipeOutput` | Raw or TPM2 data to a named pipe |
| **Transformation** | |
| `ResizeImageTransform` | Resizes an image |
| `CropImageFixedTransform` | Crops fixed borders |
| `CropImageBlackBorderTransform` | Crops black borders (letterbox) |
| `ConvertRectangleTransform` | Image to LED strip around a rectangle |
| `ConvertReverseTransform` | Reverses the LED order |
| `ConvertShiftTransform` | Rotates the LED order |
| `ConvertDimTransform` | Dims brightness |

Config parameters of every plugin are in the [documentation](https://gamadril.github.io/lightoros/).

## Build

Requires a Rust toolchain.

```
cd src
cargo build --release
```

The binary and all plugins end up in `src/target/release`.
Plugins with desktop dependencies are not part of the default build:

```
# KDE Plasma Wayland grabber, needs libpipewire-0.3-dev and clang
cargo build --release -p lightoros_input_grabber_screen_kde
```

## Run

```
src/target/release/lightoros_main -c config/linux_x_config.json [-p plugin_folder]
```

Type `stop` or `start` on stdin to control the engine.

Example configs in [config/](config):

| File | Setup |
|------|-------|
| `linux_x_config.json` | X11 ambilight |
| `linux_kde_config.json` | KDE Plasma Wayland ambilight |
| `linux_fb_config.json` | Framebuffer ambilight |
| `android_fb_config.json` | Ambilight from a remote TCP grabber (Android) |
| `config_osx_matrix_udp.json` | macOS ambilight |
| `config_effects.json` | Lua effects |

## Documentation

- User documentation: https://gamadril.github.io/lightoros/
- Development notes: [doc/development.md](doc/development.md)

## License

[MIT](LICENSE)
