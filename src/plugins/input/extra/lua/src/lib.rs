use mlua::{FromLua, Function, Lua, Value};

use lightoros_plugin_base::input::{CreateInputPluginResult, PluginInputTrait};
use lightoros_plugin_base::*;

use std::fs::File;
use std::io::Read;
use std::path::PathBuf;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use serde::Deserialize;

const NAME: &str = "LuaExtraInput";

#[derive(Copy, Clone, Debug)]
pub struct LRGB {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl FromLua for LRGB {
    fn from_lua(value: Value, _: &Lua) -> mlua::Result<Self> {
        if let Value::Table(table) = value {
            Ok(LRGB {
                r: table.raw_get(1)?,
                g: table.raw_get(2)?,
                b: table.raw_get(3)?,
            })
        } else {
            Err(mlua::Error::FromLuaConversionError {
                from: value.type_name(),
                to: "LRGB".to_string(),
                message: Some("expected table".to_string()),
            })
        }
    }
}

#[derive(Deserialize, Debug)]
struct Effect {
    name: String,
}

#[derive(Deserialize, Debug)]
struct Size {
    width: usize,
    height: usize,
}

#[derive(Deserialize, Debug)]
struct Config {
    source_folder: String,
    on_start_effect: Effect,
    screen: Size,
}

struct LuaExtraInput {
    rx: mpsc::Receiver<Vec<RGB>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    config: Config,
}

impl std::fmt::Display for LuaExtraInput {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        NAME.fmt(f)
    }
}

/**
 * Lua scripts are executed in a separate thread since they are executed in a blocking way
 */
impl LuaExtraInput {
    fn create(config: &serde_json::Value) -> CreateInputPluginResult {
        let config = plugin_config_or_return!(config.clone());

        // replaced in start_script(), the LUA thread sends data to the plugin using a channel
        let (_, rx) = mpsc::channel();

        let plugin = LuaExtraInput {
            rx,
            stop: Arc::new(AtomicBool::new(false)),
            thread: None,
            config,
        };

        Ok(Box::new(plugin))
    }
}

impl LuaExtraInput {
    fn start_script(&mut self) -> PluginResult<()> {
        let screen_width = self.config.screen.width;
        let screen_height = self.config.screen.height;

        let mut path = PathBuf::new();
        path.push(&self.config.source_folder);
        path.push([&self.config.on_start_effect.name, "lua"].join("."));
        let mut file = match File::open(&path) {
            Ok(file) => file,
            Err(error) => {
                return plugin_err!("Error opening file '{}': {}", path.display(), error);
            }
        };

        let mut contents = String::new();
        if let Err(error) = file.read_to_string(&mut contents) {
            return plugin_err!("Error reading file '{}': {}", path.display(), error);
        }

        let (thread_tx, rx) = mpsc::channel();
        self.rx = rx;
        let stop = self.stop.clone();
        let stop_sleep = self.stop.clone();
        let stopped = self.stop.clone();
        let spawned = thread::Builder::new()
            .name(NAME.to_string())
            .spawn(move || {
                let lua = Lua::new();
                let run = || -> mlua::Result<()> {
                    let lua_ctx = &lua;
                    let globals = lua_ctx.globals();

                    let args = lua_ctx.create_table()?;

                    let screen = lua_ctx.create_table()?;
                    screen.set("width", screen_width)?;
                    screen.set("height", screen_height)?;
                    globals.set("screen", screen)?;

                    let color = lua_ctx.create_table()?;
                    let hsv2rgb = lua_ctx.create_function(
                        |_, (hue, saturation, value): (i32, i32, i32)| {
                            let v = value as u8;
                            let mut red: u8 = v;
                            let mut green: u8 = v;
                            let mut blue: u8 = v;

                            if saturation > 0 {
                                let region = hue / 60;
                                let remainder = (hue - (region * 60)) * 256 / 60;

                                let p = ((value * (255 - saturation)) >> 8) as u8;
                                let q =
                                    ((value * (255 - ((saturation * remainder) >> 8))) >> 8) as u8;
                                let t = ((value * (255 - ((saturation * (255 - remainder)) >> 8)))
                                    >> 8) as u8;

                                match region {
                                    0 => {
                                        red = v;
                                        green = t;
                                        blue = p;
                                    }
                                    1 => {
                                        red = q;
                                        green = v;
                                        blue = p;
                                    }
                                    2 => {
                                        red = p;
                                        green = v;
                                        blue = t;
                                    }
                                    3 => {
                                        red = p;
                                        green = q;
                                        blue = v;
                                    }
                                    4 => {
                                        red = t;
                                        green = p;
                                        blue = v;
                                    }
                                    _ => {
                                        red = v;
                                        green = p;
                                        blue = q;
                                    }
                                }
                            }

                            Ok((
                                mlua::Value::Integer(red as i64),
                                mlua::Value::Integer(green as i64),
                                mlua::Value::Integer(blue as i64),
                            ))
                        },
                    )?;
                    color.set("hsv2rgb", hsv2rgb)?;
                    globals.set("color", color)?;
                    globals.set("args", args)?;

                    let core_functions: Vec<(&str, Function)> = vec![
                        (
                            "setScreen",
                            lua_ctx.create_function(move |_, screen: Vec<Vec<LRGB>>| {
                                let width = screen.len();
                                let height = screen.first().map_or(0, Vec::len);

                                if width != screen_width
                                    || screen.iter().any(|column| column.len() != screen_height)
                                {
                                    return Err(mlua::Error::RuntimeError(format!(
                                        "Screen size does not match. Expected: {}x{}, got: {}x{}",
                                        screen_width, screen_height, width, height
                                    )));
                                }

                                let mut out: Vec<RGB> = Vec::with_capacity(width * height);
                                for i in 0..height {
                                    for j in 0..width {
                                        let dot = screen[j][i];
                                        out.push(RGB {
                                            r: dot.r,
                                            g: dot.g,
                                            b: dot.b,
                                        });
                                    }
                                }

                                if thread_tx.send(out).is_err() {
                                    // plugin is gone, abort the script
                                    return Err(mlua::Error::RuntimeError("stopped".to_string()));
                                }
                                Ok(())
                            })?,
                        ),
                        (
                            "sleep",
                            lua_ctx.create_function(move |_, ms: u64| {
                                // sleep in slices to react to stop requests, abort the script when stopped
                                let deadline = Instant::now() + Duration::from_millis(ms);
                                while Instant::now() < deadline {
                                    if stop_sleep.load(Ordering::SeqCst) {
                                        return Err(mlua::Error::RuntimeError(
                                            "stopped".to_string(),
                                        ));
                                    }
                                    let left = deadline.saturating_duration_since(Instant::now());
                                    thread::sleep(left.min(Duration::from_millis(50)));
                                }
                                Ok(())
                            })?,
                        ),
                        (
                            "isStopRequested",
                            lua_ctx
                                .create_function(move |_, ()| Ok(stop.load(Ordering::SeqCst)))?,
                        ),
                    ];
                    let api = lua_ctx.create_table_from(core_functions)?;
                    globals.set("api", api)?;

                    lua_ctx.load(&contents).exec()
                };
                // dropping thread_tx (with the closure) makes get() return an error
                if let Err(err) = run() {
                    // scripts are ended with an error on stop, that one is expected
                    if !stopped.load(Ordering::SeqCst) {
                        eprintln!("[{}] Lua script error: {}", NAME, err);
                    }
                }
            });
        match spawned {
            Ok(handle) => self.thread = Some(handle),
            Err(err) => return plugin_err!("Error starting script thread: {}", err),
        }
        Ok(())
    }
}

impl Drop for LuaExtraInput {
    fn drop(&mut self) {
        // the script thread runs code of this library, it must end before the library is unloaded
        self.stop.store(true, Ordering::SeqCst);
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

impl PluginInputTrait for LuaExtraInput {
    fn init(&mut self) -> PluginResult<()> {
        self.start_script()
    }

    fn get(&mut self) -> PluginResult<Option<Frame>> {
        // wait on the channel until the LUA thread calls setScreen() which sends the data over the channel
        let data_out: Vec<RGB> = match self.rx.recv_timeout(POLL_TIMEOUT) {
            Ok(data) => data,
            Err(mpsc::RecvTimeoutError::Timeout) => return Ok(None),
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                return plugin_err!("Lua script is not running");
            }
        };

        let result = Frame::image(
            data_out,
            self.config.screen.width as usize,
            self.config.screen.height as usize,
        )?;
        Ok(Some(result))
    }
}

export_plugin!(input, NAME, LuaExtraInput::create);
