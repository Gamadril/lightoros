use std::thread;
use std::time::Duration;

use lightoros_plugin_base::input::{CreateInputPluginResult, PluginInputTrait};
use lightoros_plugin_base::*;

use serde::Deserialize;

const NAME: &str = "FilesystemInputTPM2";

#[derive(Deserialize, Debug)]
struct Config {
    files: Vec<String>,
    repeat: bool,
    delay_frame: u64,
    delay_file: u64,
}

struct FilesystemInput {
    config: Config,
    frame_offset: usize,
    file_index: usize,
}

impl FilesystemInput {
    fn create(config: &serde_json::Value) -> CreateInputPluginResult {
        let config = plugin_config_or_return!(config.clone());

        let plugin = FilesystemInput {
            config,
            frame_offset: 0,
            file_index: 0,
        };

        Ok(Box::new(plugin))
    }
}

impl std::fmt::Display for FilesystemInput {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        NAME.fmt(f)
    }
}

impl PluginInputTrait for FilesystemInput {
    fn init(&mut self) -> PluginResult<()> {
        Ok(())
    }

    fn get(&mut self) -> PluginResult<Option<Frame>> {
        if self.config.files.is_empty() {
            return plugin_err!("File list empty");
        }

        if self.file_index == self.config.files.len() {
            if !self.config.repeat {
                thread::sleep(POLL_TIMEOUT); // played once, nothing more to do
                return Ok(None);
            }
            self.file_index = 0;
            // ponytail: stopping waits for the configured delays, keep them short or track a deadline instead
            thread::sleep(Duration::from_millis(self.config.delay_file));
        }

        let current_file = self.config.files[self.file_index].clone();
        let (rgb, next_offset, file_len) = match read_frame(&current_file, self.frame_offset) {
            Ok(frame) => frame,
            Err(err) => {
                // skip broken files instead of failing on them forever
                self.frame_offset = 0;
                self.file_index += 1;
                return Err(err);
            }
        };

        if next_offset >= file_len {
            self.frame_offset = 0;
            self.file_index += 1;
        } else {
            self.frame_offset = next_offset;
            thread::sleep(Duration::from_millis(self.config.delay_frame));
        }

        Ok(Some(Frame::strip(rgb)))
    }
}

/// Reads the TPM2 frame at `offset`: 0xC9 0xDA, u16 size, RGB data, 0x36.
/// Returns the pixels, the offset of the next frame and the file length.
fn read_frame(path: &str, offset: usize) -> PluginResult<(Vec<RGB>, usize, usize)> {
    let data = match std::fs::read(path) {
        Ok(data) => data,
        Err(err) => return plugin_err!("Error reading file '{}': {}", path, err),
    };
    let frame = data.get(offset..).unwrap_or(&[]);
    if frame.len() < 4 || frame[0] != 0xC9 || frame[1] != 0xDA {
        return plugin_err!("'{}' is not a tpm2 file - start marker missing.", path);
    }
    let size = u16::from_be_bytes([frame[2], frame[3]]) as usize;
    let Some(payload) = frame.get(4..4 + size) else {
        return plugin_err!("'{}' is truncated.", path);
    };
    if frame.get(4 + size) != Some(&0x36) {
        return plugin_err!("'{}' is not a tpm2 file - frame end marker missing.", path);
    }
    let rgb = payload
        .chunks_exact(3)
        .map(|c| RGB {
            r: c[0],
            g: c[1],
            b: c[2],
        })
        .collect();
    Ok((rgb, offset + 4 + size + 1, data.len()))
}

export_plugin!(input, NAME, FilesystemInput::create);
