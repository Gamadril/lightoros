use std::ffi::CString;
use std::fs::File;
use std::fs::OpenOptions;
use std::io::prelude::*;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

use lightoros_plugin_base::output::{CreateOutputPluginResult, PluginOutputTrait};
use lightoros_plugin_base::*;
use serde::Deserialize;

const NAME: &str = "FilesystemPipeOutput";
const PROTOCOLS: [&str; 2] = ["tpm2", "raw"];

#[derive(Deserialize, Debug)]
struct Config {
    path: String,
    protocol: String,
}

struct FilesystemPipeOutput {
    config: Config,
    file: Option<File>,
}

impl std::fmt::Display for FilesystemPipeOutput {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        NAME.fmt(f)
    }
}

impl FilesystemPipeOutput {
    fn create(config: &serde_json::Value) -> CreateOutputPluginResult {
        let config = plugin_config_or_return!(config.clone());

        if !PROTOCOLS.contains(&config.protocol.as_ref()) {
            return plugin_err!("Unsupported protocol: {}", config.protocol);
        }

        let plugin = FilesystemPipeOutput { config, file: None };
        Ok(Box::new(plugin))
    }
}

impl PluginOutputTrait for FilesystemPipeOutput {
    fn init(&mut self) -> PluginResult<()> {
        let pipe_path = Path::new(&self.config.path);
        if pipe_path.exists() {
            if let Err(err) = std::fs::remove_file(pipe_path) {
                return plugin_err!(
                    "File '{}' already exists and could not be removed: {}",
                    &self.config.path,
                    err
                );
            }
        }

        let Ok(path) = CString::new(self.config.path.as_bytes()) else {
            return plugin_err!("Invalid pipe path '{}'", &self.config.path);
        };
        // Safety: valid C string
        if unsafe { libc::mkfifo(path.as_ptr(), 0o644) } != 0 {
            let err = std::io::Error::last_os_error();
            return plugin_err!(
                "Failed to create named pipe '{}': {}",
                &self.config.path,
                err
            );
        }

        Ok(())
    }

    fn send(&mut self, data: &Frame) -> PluginResult<()> {
        let out = if self.config.protocol == "tpm2" {
            tpm2_frame(data.rgb())?
        } else {
            data.rgb().iter().flat_map(|p| [p.r, p.g, p.b]).collect()
        };

        if self.file.is_none() {
            // non-blocking: fails right away while there is no reader, instead of waiting for one
            match OpenOptions::new()
                .write(true)
                .custom_flags(libc::O_NONBLOCK)
                .open(&self.config.path)
            {
                Ok(file) => self.file = Some(file),
                Err(err) => {
                    return plugin_err!("Error opening file '{}': {}", &self.config.path, err);
                }
            }
        }
        let Some(file) = self.file.as_mut() else {
            return Ok(());
        };

        // ponytail: frames larger than PIPE_BUF (4 KiB) can be written partially when the reader is slow,
        // the reader has to resync on the next TPM2 start byte
        if let Err(err) = file.write_all(&out) {
            // reader gone or too slow: reopen on next frame
            self.file = None;
            return plugin_err!("Could not write to file '{}': {}", &self.config.path, err);
        }
        Ok(())
    }
}

export_plugin!(output, NAME, FilesystemPipeOutput::create);
