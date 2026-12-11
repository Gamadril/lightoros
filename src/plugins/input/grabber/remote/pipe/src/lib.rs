use std::ffi::CString;
use std::fs::{File, OpenOptions};
use std::io::prelude::*;
use std::os::fd::AsRawFd;
use std::path::Path;

use lightoros_plugin_base::input::{CreateInputPluginResult, PluginInputTrait};
use lightoros_plugin_base::*;

use serde::Deserialize;

const NAME: &str = "RemoteScreenPipeGrabberInput";

#[derive(Deserialize, Debug)]
struct Config {
    path: String,
}

struct RemoteScreenPipeGrabberInput {
    path: String,
    file: Option<File>,
}

impl std::fmt::Display for RemoteScreenPipeGrabberInput {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        NAME.fmt(f)
    }
}

impl RemoteScreenPipeGrabberInput {
    fn create(config: &serde_json::Value) -> CreateInputPluginResult {
        let config = plugin_config_or_return!(config.clone());

        let plugin = RemoteScreenPipeGrabberInput {
            path: config.path.clone(),
            file: None,
        };
        Ok(Box::new(plugin))
    }

    /// Waits up to POLL_TIMEOUT for data.
    fn wait_readable(file: &File) -> std::io::Result<bool> {
        let mut fd = libc::pollfd {
            fd: file.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        // Safety: one valid pollfd
        match unsafe { libc::poll(&mut fd, 1, POLL_TIMEOUT.as_millis() as libc::c_int) } {
            -1 => Err(std::io::Error::last_os_error()),
            0 => Ok(false),
            _ => Ok(true),
        }
    }
}

impl PluginInputTrait for RemoteScreenPipeGrabberInput {
    fn init(&mut self) -> PluginResult<()> {
        // create pipe since android has no API for doing it
        let pipe_path = Path::new(&self.path);
        if pipe_path.exists() {
            if let Err(err) = std::fs::remove_file(pipe_path) {
                return plugin_err!(
                    "File '{}' already exists and could not be removed: {}",
                    &self.path,
                    err
                );
            }
        }

        let path = match CString::new(self.path.as_bytes()) {
            Ok(path) => path,
            Err(_) => return plugin_err!("Invalid pipe path '{}'", &self.path),
        };
        // Safety: valid C string
        if unsafe { libc::mkfifo(path.as_ptr(), 0o644) } != 0 {
            let err = std::io::Error::last_os_error();
            return plugin_err!("Failed to create named pipe '{}': {}", &self.path, err);
        }

        Ok(())
    }

    fn get(&mut self) -> PluginResult<Option<Frame>> {
        if self.file.is_none() {
            // read+write: on Linux the open does not wait for a writer and reads never see EOF
            match OpenOptions::new().read(true).write(true).open(&self.path) {
                Ok(file) => self.file = Some(file),
                Err(err) => return plugin_err!("Error opening file '{}': {}", &self.path, err),
            }
        }
        let Some(file) = self.file.as_mut() else {
            return Ok(None);
        };

        match Self::wait_readable(file) {
            Ok(true) => (),
            Ok(false) => return Ok(None),
            Err(err) => return plugin_err!("Error waiting for data on '{}': {}", &self.path, err),
        }

        // frame: u32 size, u16 width, u16 height, RGB data
        let mut size = [0u8; 4];
        let mut data = Vec::new();
        let result = file.read_exact(&mut size).and_then(|_| {
            data.resize(u32::from_be_bytes(size) as usize, 0);
            file.read_exact(&mut data)
        });
        if let Err(err) = result {
            self.file = None;
            return plugin_err!("Error reading file '{}': {}", &self.path, err);
        }
        if data.len() < 4 {
            return plugin_err!("Error reading file '{}': frame too short", &self.path);
        }

        let width = u16::from_be_bytes([data[0], data[1]]) as usize;
        let height = u16::from_be_bytes([data[2], data[3]]) as usize;
        if data.len() != 4 + width * height * 3 {
            return plugin_err!(
                "Error reading file '{}': wrong frame size {}",
                &self.path,
                data.len()
            );
        }

        let rgb = data[4..]
            .chunks_exact(3)
            .map(|c| RGB {
                r: c[0],
                g: c[1],
                b: c[2],
            })
            .collect();
        Ok(Some(Frame::image(rgb, width, height)?))
    }
}

export_plugin!(input, NAME, RemoteScreenPipeGrabberInput::create);
