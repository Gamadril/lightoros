use std::fmt::Display;
use std::fmt::Formatter;

pub use self::error::PluginError;
mod error;

#[derive(PartialEq, Clone, Copy, Debug)]
pub enum PluginKind {
    Input,
    Output,
    Transform,
}

pub type PluginResult<T> = Result<T, PluginError>;

/// Bumped on every incompatible change of the plugin interface.
/// Exported by each plugin as `LIGHTOROS_API_VERSION` and checked before any plugin code is called.
pub const API_VERSION: u32 = 2;

/// Upper bound for blocking calls inside plugins, see `PluginInputTrait::get`.
pub const POLL_TIMEOUT: std::time::Duration = std::time::Duration::from_millis(500);

#[cfg(feature = "input")]
pub mod input {
    use crate::*;

    pub type CreateInputPluginResult = PluginResult<Box<dyn PluginInputTrait>>;

    pub trait PluginInputTrait: Send + Display {
        fn init(&mut self) -> PluginResult<()>;
        /// Returns the next frame, or `None` if there is none yet.
        /// Must return within about `POLL_TIMEOUT`, never block forever: the pipe checks for stop requests in between.
        fn get(&mut self) -> PluginResult<Option<Frame>>;
    }
}

#[cfg(feature = "output")]
pub mod output {
    use crate::*;

    pub type CreateOutputPluginResult = PluginResult<Box<dyn PluginOutputTrait>>;

    pub trait PluginOutputTrait: Send + Display {
        fn init(&mut self) -> PluginResult<()>;
        /// Sends a frame. Must not block forever, e.g. drop the frame and return an error instead.
        fn send(&mut self, data: &Frame) -> PluginResult<()>;
    }
}

#[cfg(feature = "transform")]
pub mod transform {
    use crate::*;
    pub type CreateTransformPluginResult = PluginResult<Box<dyn PluginTransformTrait>>;

    pub trait PluginTransformTrait: Send + Display {
        fn transform(&self, data: &Frame) -> PluginResult<Frame>;
    }
}

/// One frame of pixels, row by row. LED strips are frames with height 1.
#[derive(Clone, Debug)]
pub struct Frame {
    rgb: Vec<RGB>,
    width: usize,
    height: usize,
}

impl Frame {
    /// Image frame, fails if the pixel count does not match the size.
    pub fn image(rgb: Vec<RGB>, width: usize, height: usize) -> PluginResult<Frame> {
        if width.checked_mul(height) != Some(rgb.len()) {
            return plugin_err!(
                "Frame size {}x{} does not match pixel count {}",
                width,
                height,
                rgb.len()
            );
        }
        Ok(Frame { rgb, width, height })
    }

    /// LED strip frame (height 1).
    pub fn strip(rgb: Vec<RGB>) -> Frame {
        let width = rgb.len();
        Frame {
            rgb,
            width,
            height: 1,
        }
    }

    pub fn rgb(&self) -> &[RGB] {
        &self.rgb
    }

    pub fn width(&self) -> usize {
        self.width
    }

    pub fn height(&self) -> usize {
        self.height
    }
}

pub struct PluginInfo {
    pub api_version: u32,
    pub name: &'static str,
    pub kind: PluginKind,
    pub filename: &'static str,
}

impl Display for PluginInfo {
    fn fmt(&self, f: &mut Formatter) -> std::fmt::Result {
        write!(f, "{}: {}", self.name, self.filename)
    }
}

#[derive(Copy, Clone, Debug)]
pub struct RGB {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Display for RGB {
    fn fmt(&self, f: &mut Formatter) -> std::fmt::Result {
        write!(f, "({},{},{})", self.r, self.g, self.b)
    }
}

pub struct Logger {
    name: String,
}

pub trait LoggerTrait {
    fn error(&self, msg: &str);
    fn debug(&self, msg: &str);
}

impl Logger {
    pub fn new(name: String) -> Logger {
        Logger { name }
    }
}

impl LoggerTrait for Logger {
    fn error(&self, msg: &str) {
        eprintln!("[{}] {}", &self.name, msg);
    }
    #[cfg(debug_assertions)]
    fn debug(&self, msg: &str) {
        println!("[{}] {}", &self.name, msg);
    }

    #[cfg(not(debug_assertions))]
    fn debug(&self, _msg: &str) {}
}

#[macro_export]
macro_rules! get_u32 {
    ($vec: expr, $offset: expr) => {{
        let result = u32::from($vec[$offset]) << 24
            | u32::from($vec[1 + $offset]) << 16
            | u32::from($vec[2 + $offset]) << 8
            | u32::from($vec[3 + $offset]);
        result
    }};
}

#[macro_export]
macro_rules! get_u16 {
    ($vec: expr, $offset: expr) => {{
        let result = u16::from($vec[$offset]) << 8 | u16::from($vec[1 + $offset]);
        result
    }};
}

#[macro_export]
macro_rules! plugin_err {
    ($($arg:tt)*) => {
        Err(PluginError::new(format!($($arg)*)))
    }
}

/// Exports the symbols the engine looks up: `LIGHTOROS_API_VERSION`, `info` and `create`.
///
/// `export_plugin!(input, NAME, MyPlugin::create);` (kinds: input, output, transform)
#[macro_export]
macro_rules! export_plugin {
    (input, $name:expr, $create:path) => {
        $crate::export_plugin!(@ $name, $crate::PluginKind::Input, $create, $crate::input::CreateInputPluginResult);
    };
    (output, $name:expr, $create:path) => {
        $crate::export_plugin!(@ $name, $crate::PluginKind::Output, $create, $crate::output::CreateOutputPluginResult);
    };
    (transform, $name:expr, $create:path) => {
        $crate::export_plugin!(@ $name, $crate::PluginKind::Transform, $create, $crate::transform::CreateTransformPluginResult);
    };
    (@ $name:expr, $kind:expr, $create:path, $result:ty) => {
        #[unsafe(no_mangle)]
        pub static LIGHTOROS_API_VERSION: u32 = $crate::API_VERSION;

        #[unsafe(no_mangle)]
        pub fn info() -> $crate::PluginInfo {
            $crate::PluginInfo {
                api_version: $crate::API_VERSION,
                name: $name,
                kind: $kind,
                filename: env!("CARGO_PKG_NAME"),
            }
        }

        #[unsafe(no_mangle)]
        pub fn create(config: &serde_json::Value) -> $result {
            $create(config)
        }
    };
}

#[macro_export]
macro_rules! plugin_config_or_return {
    ($cfg:expr) => {{
        let config: Config = match serde_json::from_value($cfg.clone()) {
            Ok(config) => config,
            Err(err) => return plugin_err!("Error deserializing configuration: {}", err),
        };
        config
    }};
}

#[macro_export]
macro_rules! print_image {
    ($data: expr, $width: expr, $height: expr, $name: expr) => {{
        let path = $name.to_owned();
        let p = Path::new(&path);
        if !p.exists() {
            let size = $width as usize * $height as usize;
            let mut buffer: Vec<u8> = Vec::with_capacity(size * 3);
            for i in 0..size {
                let pixel: &RGB = &$data[i];
                buffer.push(pixel.r);
                buffer.push(pixel.g);
                buffer.push(pixel.b);
            }
            image::save_buffer(
                path,
                buffer.as_ref(),
                $width as u32,
                $height as u32,
                image::ColorType::Rgb8,
            )
            .unwrap();
        }
    }};
}

/// TPM2 data frame: 0xC9 0xDA, u16 data size, pixels as G R B, 0x36.
pub fn tpm2_frame(rgb: &[RGB]) -> PluginResult<Vec<u8>> {
    let size = rgb.len() * 3;
    if size > u16::MAX as usize {
        return plugin_err!("Frame too large for TPM2: {} bytes", size);
    }
    let mut out = Vec::with_capacity(size + 5);
    out.extend_from_slice(&[0xC9, 0xDA]);
    out.extend_from_slice(&(size as u16).to_be_bytes());
    for pixel in rgb {
        out.extend_from_slice(&[pixel.g, pixel.r, pixel.b]);
    }
    out.push(0x36);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_size_must_match() {
        let pixel = RGB { r: 1, g: 2, b: 3 };
        assert!(Frame::image(vec![pixel; 6], 3, 2).is_ok());
        assert!(Frame::image(vec![pixel; 5], 3, 2).is_err());
        assert!(Frame::image(Vec::new(), usize::MAX, 2).is_err());
        assert_eq!(Frame::strip(vec![pixel; 4]).width(), 4);
    }

    #[test]
    fn tpm2_frame_encoding() {
        let out = tpm2_frame(&[RGB { r: 1, g: 2, b: 3 }]).unwrap();
        assert_eq!(out, vec![0xC9, 0xDA, 0, 3, 2, 1, 3, 0x36]);
        assert!(tpm2_frame(&vec![RGB { r: 0, g: 0, b: 0 }; 30000]).is_err());
    }
}
