use std::io::{ErrorKind, prelude::*};
use std::os::unix::net::UnixStream;
use uds::*;

use lightoros_plugin_base::input::{CreateInputPluginResult, PluginInputTrait};
use lightoros_plugin_base::*;

use serde::Deserialize;

const NAME: &str = "RemoteScreenUnixSocketGrabberInput";

#[derive(Deserialize, Debug)]
struct Config {
    client_name: String,
    path: String,
    width: u16,
    height: u16,
}

struct RemoteScreenUnixSocketGrabberInput {
    config: Config,
    address: uds::UnixSocketAddr,
    stream: Option<UnixStream>,
}

impl std::fmt::Display for RemoteScreenUnixSocketGrabberInput {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        NAME.fmt(f)
    }
}

impl RemoteScreenUnixSocketGrabberInput {
    fn create(config: &serde_json::Value) -> CreateInputPluginResult {
        let config = plugin_config_or_return!(config.clone());

        let address = match uds::UnixSocketAddr::from_abstract(&config.path) {
            Ok(address) => address,
            Err(err) => {
                return plugin_err!(
                    "Unable to parse path as abstract socket address {}: {}",
                    &config.path,
                    err
                );
            }
        };

        let plugin = RemoteScreenUnixSocketGrabberInput {
            config,
            address,
            stream: None,
        };
        Ok(Box::new(plugin))
    }

    /// Connects and tells the grabber our name and the wanted frame size.
    fn connect(&mut self) -> std::io::Result<UnixStream> {
        let mut stream = UnixStream::connect_to_unix_addr(&self.address)?;
        stream.set_read_timeout(Some(POLL_TIMEOUT))?;
        stream.set_write_timeout(Some(POLL_TIMEOUT))?;

        let name = self.config.client_name.as_bytes();
        let mut message = Vec::with_capacity(name.len() + 3);
        message.extend_from_slice(&(name.len() as u16 + 1).to_be_bytes()); // +1: CMD byte
        message.push(0x10);
        message.extend_from_slice(name);
        stream.write_all(&message)?;

        let mut message = vec![0, 5, 0x20]; // size: u16 width, u16 height, u8 CMD
        message.extend_from_slice(&self.config.width.to_be_bytes());
        message.extend_from_slice(&self.config.height.to_be_bytes());
        stream.write_all(&message)?;

        Ok(stream)
    }

    /// Reads one frame of raw RGB data. `None` if nothing arrived in time.
    fn read_frame(stream: &mut UnixStream, size: usize) -> std::io::Result<Option<Vec<u8>>> {
        let mut data = vec![0u8; size];
        match stream.read(&mut data[..1]) {
            Ok(0) => return Err(ErrorKind::UnexpectedEof.into()),
            Ok(_) => (),
            Err(err) if matches!(err.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                return Ok(None);
            }
            Err(err) => return Err(err),
        }
        // the rest of a started frame is expected in time, otherwise the connection is reset
        stream.read_exact(&mut data[1..])?;
        Ok(Some(data))
    }
}

impl PluginInputTrait for RemoteScreenUnixSocketGrabberInput {
    fn init(&mut self) -> PluginResult<()> {
        // grabber might not be running yet, get() retries
        self.stream = self.connect().ok();
        Ok(())
    }

    fn get(&mut self) -> PluginResult<Option<Frame>> {
        let mut stream = match self.stream.take() {
            Some(stream) => stream,
            None => match self.connect() {
                Ok(stream) => stream,
                Err(err) => {
                    return plugin_err!("Error connecting to remote grabber server: {}", err);
                }
            },
        };

        let (width, height) = (self.config.width as usize, self.config.height as usize);
        // on errors the stream is dropped and a new connection is made on the next call
        let data = match Self::read_frame(&mut stream, width * height * 3) {
            Ok(Some(data)) => data,
            Ok(None) => {
                self.stream = Some(stream);
                return Ok(None);
            }
            Err(err) => return plugin_err!("Error reading from remote grabber server: {}", err),
        };
        self.stream = Some(stream);

        let rgb = data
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

export_plugin!(input, NAME, RemoteScreenUnixSocketGrabberInput::create);
