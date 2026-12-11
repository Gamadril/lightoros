#![cfg(target_os = "linux")]
//! Screen grabber for KDE Plasma on Wayland.
//! KWin creates a PipeWire stream for the selected monitor via the `zkde_screencast_unstable_v1`
//! protocol, frames are read from that stream.

use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use lightoros_plugin_base::input::{CreateInputPluginResult, PluginInputTrait};
use lightoros_plugin_base::*;
use pipewire as pw;
use pw::spa;
use serde::Deserialize;

use wayland::Wayland;

mod wayland;

const NAME: &str = "KdeScreenGrabberInput";

#[derive(Deserialize, Debug)]
struct Config {
    /// index of the monitor, ordered left to right, then top to bottom
    #[serde(default)]
    monitor: usize,
    delay_frame: u64,
}

/// Latest frame or error, written by the capture thread.
#[derive(Default)]
struct State {
    frame: Option<Frame>,
    error: Option<String>,
}

type Shared = Arc<(Mutex<State>, Condvar)>;

fn publish(shared: &Shared, update: impl FnOnce(&mut State)) {
    let mut state = shared.0.lock().unwrap_or_else(PoisonError::into_inner);
    update(&mut state);
    shared.1.notify_all();
}

struct Worker {
    quit: pw::channel::Sender<()>,
    thread: JoinHandle<()>,
}

struct KdeScreenGrabberInput {
    config: Config,
    logger: Logger,
    shared: Shared,
    worker: Option<Worker>,
}

impl KdeScreenGrabberInput {
    fn create(config: &serde_json::Value) -> CreateInputPluginResult {
        let config = plugin_config_or_return!(config.clone());
        Ok(Box::new(KdeScreenGrabberInput {
            config,
            logger: Logger::new(NAME.to_string()),
            shared: Shared::default(),
            worker: None,
        }))
    }

    fn start(&mut self) -> PluginResult<()> {
        let (wayland, node) = Wayland::stream_monitor(self.config.monitor, &self.logger)?;
        publish(&self.shared, |state| *state = State::default());

        let (quit, quit_receiver) = pw::channel::channel();
        let shared = self.shared.clone();
        let delay = Duration::from_millis(self.config.delay_frame);
        let thread = std::thread::Builder::new()
            .name(NAME.to_string())
            .spawn(move || {
                // KWin ends the stream when the Wayland connection is closed
                let _wayland = wayland;
                if let Err(err) = capture(node, delay, &shared, quit_receiver) {
                    publish(&shared, |state| state.error = Some(format!("PipeWire: {}", err)));
                }
            });
        match thread {
            Ok(thread) => {
                self.worker = Some(Worker { quit, thread });
                Ok(())
            }
            Err(err) => plugin_err!("Cannot start capture thread: {}", err),
        }
    }

    fn stop(&mut self) {
        if let Some(worker) = self.worker.take() {
            let _ = worker.quit.send(());
            let _ = worker.thread.join();
        }
    }
}

impl Drop for KdeScreenGrabberInput {
    fn drop(&mut self) {
        self.stop();
    }
}

impl std::fmt::Display for KdeScreenGrabberInput {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        NAME.fmt(f)
    }
}

impl PluginInputTrait for KdeScreenGrabberInput {
    fn init(&mut self) -> PluginResult<()> {
        self.start()
    }

    fn get(&mut self) -> PluginResult<Option<Frame>> {
        if self.worker.is_none() {
            self.start()?; // restart after an error
        }
        let (lock, condvar) = &*self.shared;
        let state = lock.lock().unwrap_or_else(PoisonError::into_inner);
        let (mut state, _) = condvar
            .wait_timeout_while(state, POLL_TIMEOUT, |s| {
                s.frame.is_none() && s.error.is_none()
            })
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(err) = state.error.take() {
            drop(state);
            self.stop();
            return plugin_err!("{}", err);
        }
        Ok(state.frame.take())
    }
}

export_plugin!(input, NAME, KdeScreenGrabberInput::create);

struct Capture {
    format: spa::param::video::VideoInfoRaw,
    last: Option<Instant>,
}

/// Runs the PipeWire loop for `node` until `quit` receives a message or the stream fails.
fn capture(
    node: u32,
    delay: Duration,
    shared: &Shared,
    quit: pw::channel::Receiver<()>,
) -> Result<(), pw::Error> {
    pw::init();
    let mainloop = pw::main_loop::MainLoopRc::new(None)?;
    let context = pw::context::ContextRc::new(&mainloop, None)?;
    let core = context.connect_rc(None)?;

    let _quit = quit.attach(mainloop.loop_(), {
        let mainloop = mainloop.clone();
        move |_| mainloop.quit()
    });

    let props = pw::properties::properties! {
        *pw::keys::MEDIA_TYPE => "Video",
        *pw::keys::MEDIA_CATEGORY => "Capture",
        *pw::keys::MEDIA_ROLE => "Screen",
    };
    let stream = pw::stream::StreamBox::new(&core, "lightoros", props)?;

    let fail = {
        let shared = shared.clone();
        let mainloop = mainloop.clone();
        move |error: String| {
            publish(&shared, |state| state.error = Some(error));
            mainloop.quit();
        }
    };
    let fail_state = fail.clone();
    let fail_param = fail.clone();
    let shared = shared.clone();

    let user_data = Capture {
        format: Default::default(),
        last: None,
    };
    let _listener = stream
        .add_local_listener_with_user_data(user_data)
        .state_changed(move |_, _, _, new| match new {
            pw::stream::StreamState::Error(err) => fail_state(format!("stream error: {}", err)),
            pw::stream::StreamState::Unconnected => fail_state("stream closed".to_string()),
            _ => (),
        })
        .param_changed(move |_, capture, id, param| {
            let Some(param) = param else { return };
            if id != spa::param::ParamType::Format.as_raw() {
                return;
            }
            if let Err(err) = capture.format.parse(param) {
                fail_param(format!("cannot parse video format: {}", err));
            }
        })
        .process(move |stream, capture| {
            let Some(mut buffer) = stream.dequeue_buffer() else {
                return;
            };
            if capture.last.is_some_and(|last| last.elapsed() < delay) {
                return; // rate limit: skip the conversion, the buffer is given back on drop
            }
            let datas = buffer.datas_mut();
            let Some(data) = datas.first_mut() else {
                return;
            };
            let chunk = data.chunk();
            let (offset, stride) = (chunk.offset() as usize, chunk.stride().max(0) as usize);
            let Some(bytes) = data.data() else {
                fail("buffer not mappable, only shared memory buffers are supported".to_string());
                return;
            };
            let size = capture.format.size();
            let Some(order) = channel_order(capture.format.format()) else {
                fail(format!("unsupported video format {:?}", capture.format.format()));
                return;
            };
            let layout = Layout {
                width: size.width as usize,
                height: size.height as usize,
                offset,
                stride,
                order,
            };
            if let Some(frame) = to_frame(bytes, &layout) {
                capture.last = Some(Instant::now());
                publish(&shared, |state| state.frame = Some(frame));
            }
        })
        .register()?;

    let format = video_format_pod()?;
    let mut params = [spa::pod::Pod::from_bytes(&format).ok_or(pw::Error::CreationFailed)?];
    stream.connect(
        spa::utils::Direction::Input,
        Some(node),
        pw::stream::StreamFlags::AUTOCONNECT | pw::stream::StreamFlags::MAP_BUFFERS,
        &mut params,
    )?;

    mainloop.run();
    Ok(())
}

/// Accepted formats: 32 bit RGB variants without modifiers, so KWin sends shared memory buffers.
fn video_format_pod() -> Result<Vec<u8>, pw::Error> {
    use spa::param::format::{FormatProperties, MediaSubtype, MediaType};
    use spa::param::video::VideoFormat;
    use spa::pod::{Value, object, property};
    use spa::utils::{Fraction, Rectangle, SpaTypes};

    let obj = object!(
        SpaTypes::ObjectParamFormat,
        spa::param::ParamType::EnumFormat,
        property!(FormatProperties::MediaType, Id, MediaType::Video),
        property!(FormatProperties::MediaSubtype, Id, MediaSubtype::Raw),
        property!(
            FormatProperties::VideoFormat,
            Choice,
            Enum,
            Id,
            VideoFormat::BGRx,
            VideoFormat::BGRx,
            VideoFormat::RGBx,
            VideoFormat::BGRA,
            VideoFormat::RGBA,
        ),
        property!(
            FormatProperties::VideoSize,
            Choice,
            Range,
            Rectangle,
            Rectangle { width: 1920, height: 1080 },
            Rectangle { width: 1, height: 1 },
            Rectangle { width: 16384, height: 16384 }
        ),
        property!(
            FormatProperties::VideoFramerate,
            Choice,
            Range,
            Fraction,
            Fraction { num: 30, denom: 1 },
            Fraction { num: 0, denom: 1 },
            Fraction { num: 1000, denom: 1 }
        ),
    );
    match spa::pod::serialize::PodSerializer::serialize(
        std::io::Cursor::new(Vec::new()),
        &Value::Object(obj),
    ) {
        Ok((cursor, _)) => Ok(cursor.into_inner()),
        Err(_) => Err(pw::Error::CreationFailed),
    }
}

/// Byte positions of red, green and blue in a 4 byte pixel.
fn channel_order(format: spa::param::video::VideoFormat) -> Option<[usize; 3]> {
    use spa::param::video::VideoFormat;
    match format {
        VideoFormat::BGRx | VideoFormat::BGRA => Some([2, 1, 0]),
        VideoFormat::RGBx | VideoFormat::RGBA => Some([0, 1, 2]),
        _ => None,
    }
}

struct Layout {
    width: usize,
    height: usize,
    offset: usize,
    /// bytes per row, 0 means tightly packed
    stride: usize,
    order: [usize; 3],
}

/// Converts a 4 byte per pixel buffer to a frame, `None` if the buffer is too small.
fn to_frame(bytes: &[u8], layout: &Layout) -> Option<Frame> {
    let row_len = layout.width * 4;
    let stride = if layout.stride == 0 { row_len } else { layout.stride };
    if layout.width == 0 || layout.height == 0 || stride < row_len {
        return None;
    }
    let needed = layout.offset + (layout.height - 1) * stride + row_len;
    if bytes.len() < needed {
        return None;
    }
    let [r, g, b] = layout.order;
    let mut rgb = Vec::with_capacity(layout.width * layout.height);
    for y in 0..layout.height {
        let row = &bytes[layout.offset + y * stride..][..row_len];
        rgb.extend(row.as_chunks::<4>().0.iter().map(|p| RGB {
            r: p[r],
            g: p[g],
            b: p[b],
        }));
    }
    Frame::image(rgb, layout.width, layout.height).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_strided_bgrx() {
        // 2x2 pixels, BGRx, stride 12 (4 bytes padding per row), offset 1
        let mut bytes = vec![0xEE];
        bytes.extend([3, 2, 1, 0, 6, 5, 4, 0, 9, 9, 9, 9]);
        bytes.extend([9, 8, 7, 0, 12, 11, 10, 0, 9, 9, 9, 9]);
        let layout = Layout {
            width: 2,
            height: 2,
            offset: 1,
            stride: 12,
            order: [2, 1, 0],
        };
        let frame = to_frame(&bytes, &layout).unwrap();
        let reds: Vec<u8> = frame.rgb().iter().map(|p| p.r).collect();
        assert_eq!(reds, vec![1, 4, 7, 10]);
        assert_eq!(frame.rgb()[3].b, 12);

        let short = &bytes[..bytes.len() - 5];
        assert!(to_frame(short, &layout).is_none());
    }
}
