use std::io::{ErrorKind, prelude::*};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};

use lightoros_plugin_base::input::{CreateInputPluginResult, PluginInputTrait};
use lightoros_plugin_base::*;

use serde::Deserialize;

const NAME: &str = "RemoteScreenTcpGrabberInput";

const CMD_SIZE: u8 = 0x20;
const CMD_NAME: u8 = 0x10;

#[derive(Deserialize, Debug)]
struct Config {
    #[serde(alias = "name")]
    client_name: String,
    address: String,
    port: u16,
    width: u16,
    height: u16,
}

struct RemoteScreenTcpGrabberInput {
    config: Config,
    address: SocketAddr,
    stream: Option<TcpStream>,
}

impl std::fmt::Display for RemoteScreenTcpGrabberInput {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        NAME.fmt(f)
    }
}

impl RemoteScreenTcpGrabberInput {
    fn create(config: &serde_json::Value) -> CreateInputPluginResult {
        let config = plugin_config_or_return!(config.clone());

        let address = match (config.address.as_str(), config.port).to_socket_addrs() {
            Ok(mut addresses) => match addresses.next() {
                Some(address) => address,
                None => return plugin_err!("No address found for '{}'", config.address),
            },
            Err(err) => return plugin_err!("Error parsing IP address: {}", err),
        };

        let plugin = RemoteScreenTcpGrabberInput {
            config,
            address,
            stream: None,
        };
        Ok(Box::new(plugin))
    }

    /// Connects and tells the grabber our name and the wanted frame size.
    fn connect(&mut self) -> std::io::Result<TcpStream> {
        let mut stream = TcpStream::connect_timeout(&self.address, POLL_TIMEOUT)?;
        stream.set_read_timeout(Some(POLL_TIMEOUT))?;
        stream.set_write_timeout(Some(POLL_TIMEOUT))?;

        let name = self.config.client_name.as_bytes();
        let mut message = Vec::with_capacity(name.len() + 3);
        message.extend_from_slice(&(name.len() as u16 + 1).to_be_bytes()); // +1: CMD byte
        message.push(CMD_NAME);
        message.extend_from_slice(name);
        stream.write_all(&message)?;

        let mut message = vec![0, 5, CMD_SIZE]; // size: u16 width, u16 height, u8 CMD
        message.extend_from_slice(&self.config.width.to_be_bytes());
        message.extend_from_slice(&self.config.height.to_be_bytes());
        stream.write_all(&message)?;

        Ok(stream)
    }

    /// Reads one frame: u32 size, u16 width, u16 height, RGB data. `None` if nothing arrived in time.
    fn read_frame(stream: &mut TcpStream) -> std::io::Result<Option<(u16, u16, Vec<u8>)>> {
        let mut size = [0u8; 4];
        match stream.read(&mut size[..1]) {
            Ok(0) => return Err(ErrorKind::UnexpectedEof.into()),
            Ok(_) => (),
            Err(err) if matches!(err.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                return Ok(None);
            }
            Err(err) => return Err(err),
        }
        // the rest of a started frame is expected in time, otherwise the connection is reset
        stream.read_exact(&mut size[1..])?;
        let mut data = vec![0u8; u32::from_be_bytes(size) as usize];
        stream.read_exact(&mut data)?;
        if data.len() < 4 {
            return Err(std::io::Error::new(
                ErrorKind::InvalidData,
                "frame too short",
            ));
        }
        let width = u16::from_be_bytes([data[0], data[1]]);
        let height = u16::from_be_bytes([data[2], data[3]]);
        Ok(Some((width, height, data.split_off(4))))
    }
}

impl PluginInputTrait for RemoteScreenTcpGrabberInput {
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

        // on errors the stream is dropped and a new connection is made on the next call
        let (width, height, data) = match Self::read_frame(&mut stream) {
            Ok(Some(frame)) => frame,
            Ok(None) => {
                self.stream = Some(stream);
                return Ok(None);
            }
            Err(err) => return plugin_err!("Error reading from remote grabber server: {}", err),
        };

        if width != self.config.width || height != self.config.height {
            return plugin_err!(
                "Remote grabber is not using set resolution. Config: {}x{}, Grabber: {}x{}",
                self.config.width,
                self.config.height,
                width,
                height
            );
        }
        if data.len() != width as usize * height as usize * 3 {
            return plugin_err!(
                "Error reading from remote grabber server: wrong frame size {}",
                data.len()
            );
        }
        self.stream = Some(stream);

        let rgb = data
            .chunks_exact(3)
            .map(|c| RGB {
                r: c[0],
                g: c[1],
                b: c[2],
            })
            .collect();
        Ok(Some(Frame::image(rgb, width as usize, height as usize)?))
    }
}

export_plugin!(input, NAME, RemoteScreenTcpGrabberInput::create);
