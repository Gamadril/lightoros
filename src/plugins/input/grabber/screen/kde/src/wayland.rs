//! Asks KWin for a PipeWire stream of one monitor.

use lightoros_plugin_base::*;
use wayland_client::protocol::wl_output::{self, WlOutput};
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::{Connection, Dispatch, EventQueue, QueueHandle, WEnum};

use protocol::zkde_screencast_stream_unstable_v1::{self, ZkdeScreencastStreamUnstableV1};
use protocol::zkde_screencast_unstable_v1::ZkdeScreencastUnstableV1;

#[allow(non_upper_case_globals, non_camel_case_types, unused_imports, dead_code)]
mod protocol {
    #[allow(clippy::single_component_path_imports)] // the generated code uses `super::wayland_client`
    use wayland_client;
    use wayland_client::protocol::*;

    pub mod __interfaces {
        use wayland_client::protocol::__interfaces::*;
        wayland_scanner::generate_interfaces!("protocols/zkde-screencast-unstable-v1.xml");
    }
    use self::__interfaces::*;

    wayland_scanner::generate_client_code!("protocols/zkde-screencast-unstable-v1.xml");
}

const SCREENCAST: &str = "zkde_screencast_unstable_v1";
/// Version 6 replaces the `created` event carrying the node id.
const SCREENCAST_VERSION: u32 = 5;
const POINTER_HIDDEN: u32 = 1;

struct Output {
    proxy: WlOutput,
    name: String,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
}

impl std::fmt::Display for Output {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{} {}x{} at {},{}", self.name, self.width, self.height, self.x, self.y)
    }
}

#[derive(Default)]
struct State {
    outputs: Vec<Output>,
    screencast: Option<ZkdeScreencastUnstableV1>,
    node: Option<u32>,
    error: Option<String>,
}

/// Wayland connection with an active screencast stream. Dropping it ends the stream.
// ponytail: events are not dispatched after start, KWin buffers the few output events in the socket
pub struct Wayland {
    _queue: EventQueue<State>,
    _state: State,
    _stream: ZkdeScreencastStreamUnstableV1,
    _connection: Connection,
}

impl Wayland {
    /// Streams monitor `index` (ordered left to right, then top to bottom), returns the PipeWire node id.
    pub fn stream_monitor(index: usize, logger: &Logger) -> PluginResult<(Wayland, u32)> {
        let connection = match Connection::connect_to_env() {
            Ok(connection) => connection,
            Err(err) => return plugin_err!("Cannot connect to the Wayland display: {}", err),
        };
        let mut queue = connection.new_event_queue();
        let qh = queue.handle();
        connection.display().get_registry(&qh, ());

        let mut state = State::default();
        // first round trip binds the globals, the second one receives the output details
        for _ in 0..2 {
            if let Err(err) = queue.roundtrip(&mut state) {
                return plugin_err!("Wayland error: {}", err);
            }
        }

        state.outputs.sort_by_key(|o| (o.x, o.y));
        for (i, output) in state.outputs.iter().enumerate() {
            logger.debug(&format!("monitor {}: {}", i, output));
        }
        let Some(output) = state.outputs.get(index) else {
            let available: Vec<String> = (state.outputs.iter().enumerate())
                .map(|(i, o)| format!("{}: {}", i, o))
                .collect();
            return plugin_err!(
                "Monitor {} not found, available: {}",
                index,
                available.join("; ")
            );
        };
        let Some(screencast) = &state.screencast else {
            let exe = std::env::current_exe().unwrap_or_default();
            return plugin_err!(
                "KWin does not allow '{}' to capture the screen. Install a .desktop file with \
                 'Exec={}' and 'X-KDE-Wayland-Interfaces={}', see the plugin description.",
                exe.display(),
                exe.display(),
                SCREENCAST
            );
        };
        logger.debug(&format!("streaming monitor {}: {}", index, output));

        let stream = screencast.stream_output(&output.proxy, POINTER_HIDDEN, &qh, ());
        while state.node.is_none() && state.error.is_none() {
            if let Err(err) = queue.blocking_dispatch(&mut state) {
                return plugin_err!("Wayland error: {}", err);
            }
        }
        if let Some(err) = state.error.take() {
            return plugin_err!("KWin refused the screencast: {}", err);
        }
        let node = state.node.unwrap_or_default();
        let wayland = Wayland {
            _queue: queue,
            _state: state,
            _stream: stream,
            _connection: connection,
        };
        Ok((wayland, node))
    }
}

impl Dispatch<WlRegistry, ()> for State {
    fn event(
        state: &mut Self,
        registry: &WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        let wl_registry::Event::Global {
            name,
            interface,
            version,
        } = event
        else {
            return;
        };
        if interface == "wl_output" {
            let index = state.outputs.len();
            let proxy = registry.bind::<WlOutput, _, _>(name, version.min(4), qh, index);
            state.outputs.push(Output {
                proxy,
                name: format!("output{}", index),
                x: 0,
                y: 0,
                width: 0,
                height: 0,
            });
        } else if interface == SCREENCAST {
            let version = version.min(SCREENCAST_VERSION);
            state.screencast = Some(registry.bind(name, version, qh, ()));
        }
    }
}

impl Dispatch<WlOutput, usize> for State {
    fn event(
        state: &mut Self,
        _: &WlOutput,
        event: wl_output::Event,
        index: &usize,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(output) = state.outputs.get_mut(*index) else {
            return;
        };
        match event {
            wl_output::Event::Geometry { x, y, .. } => (output.x, output.y) = (x, y),
            wl_output::Event::Mode {
                flags: WEnum::Value(flags),
                width,
                height,
                ..
            } if flags.contains(wl_output::Mode::Current) => {
                (output.width, output.height) = (width, height)
            }
            wl_output::Event::Name { name } => output.name = name,
            _ => (),
        }
    }
}

impl Dispatch<ZkdeScreencastUnstableV1, ()> for State {
    fn event(
        _: &mut Self,
        _: &ZkdeScreencastUnstableV1,
        _: protocol::zkde_screencast_unstable_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ZkdeScreencastStreamUnstableV1, ()> for State {
    fn event(
        state: &mut Self,
        _: &ZkdeScreencastStreamUnstableV1,
        event: zkde_screencast_stream_unstable_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            zkde_screencast_stream_unstable_v1::Event::Created { node } => state.node = Some(node),
            zkde_screencast_stream_unstable_v1::Event::Failed { error } => {
                state.error = Some(error)
            }
            zkde_screencast_stream_unstable_v1::Event::Closed => {
                state.error = Some("stream closed".to_string())
            }
            _ => (),
        }
    }
}
