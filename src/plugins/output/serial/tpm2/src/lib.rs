use serde::Deserialize;

use std::io::prelude::*;

use lightoros_plugin_base::output::{CreateOutputPluginResult, PluginOutputTrait};
use lightoros_plugin_base::*;

const NAME: &str = "SerialOutputTPM2";

#[derive(Deserialize, Debug)]
struct Config {
    port: String,
    #[serde(default = "default_baud_rate")]
    baud_rate: u32,
}

fn default_baud_rate() -> u32 {
    115_200
}

struct SerialTpm2Output {
    config: Config,
    serial: Option<Box<dyn serialport::SerialPort>>,
}

impl std::fmt::Display for SerialTpm2Output {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        NAME.fmt(f)
    }
}

impl SerialTpm2Output {
    fn create(config: &serde_json::Value) -> CreateOutputPluginResult {
        let config = plugin_config_or_return!(config.clone());

        let plugin = SerialTpm2Output {
            config,
            serial: None,
        };

        Ok(Box::new(plugin))
    }
}

impl PluginOutputTrait for SerialTpm2Output {
    fn init(&mut self) -> PluginResult<()> {
        Ok(())
    }

    fn send(&mut self, data: &Frame) -> PluginResult<()> {
        if self.serial.is_none() {
            match serialport::new(&self.config.port, self.config.baud_rate)
                .timeout(POLL_TIMEOUT)
                .open()
            {
                Ok(serial) => self.serial = Some(serial),
                Err(err) => {
                    return plugin_err!(
                        "Could not open serial port '{}': {}",
                        self.config.port,
                        err
                    );
                }
            }
        }

        let out = tpm2_frame(data.rgb())?;

        let Some(serial) = self.serial.as_mut() else {
            return plugin_err!("Serial port '{}' is not open", self.config.port);
        };
        if let Err(err) = serial.write_all(&out) {
            // reopen on next frame
            self.serial = None;
            return plugin_err!(
                "Could not write to serial port '{}': {}",
                self.config.port,
                err
            );
        }
        Ok(())
    }
}

export_plugin!(output, NAME, SerialTpm2Output::create);
