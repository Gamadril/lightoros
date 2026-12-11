use serde::Deserialize;

use std::net;

use lightoros_plugin_base::output::{CreateOutputPluginResult, PluginOutputTrait};
use lightoros_plugin_base::*;

const NAME: &str = "NetUdpOutputTPM2";

#[derive(Deserialize, Debug)]
struct Config {
    ip: String,
    port: u16,
    max_packet_length: u16,
}

/// TPM2.net packet: 0x9C 0xDA, u16 data size, packet number, packet count, data, 0x36
const NET_OVERHEAD: usize = 7;

struct NetUdpTpm2Output {
    address: net::SocketAddr,
    max_packet_length: usize,
    socket: Option<net::UdpSocket>,
}

impl std::fmt::Display for NetUdpTpm2Output {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        NAME.fmt(f)
    }
}

impl NetUdpTpm2Output {
    fn create(config: &serde_json::Value) -> CreateOutputPluginResult {
        let config = plugin_config_or_return!(config.clone());

        let address = match format!("{}:{}", config.ip, config.port).parse::<net::SocketAddr>() {
            Ok(address) => address,
            Err(err) => return plugin_err!("Error parsing IP address: {}", err),
        };
        let max_packet_length = config.max_packet_length as usize;
        if max_packet_length < NET_OVERHEAD + 3 {
            return plugin_err!("max_packet_length must be at least {}", NET_OVERHEAD + 3);
        }

        Ok(Box::new(NetUdpTpm2Output {
            address,
            max_packet_length,
            socket: None,
        }))
    }

    fn send_packet(&mut self, packet: &[u8]) -> PluginResult<()> {
        if self.socket.is_none() {
            match net::UdpSocket::bind("0.0.0.0:0") {
                Ok(socket) => self.socket = Some(socket),
                Err(err) => return plugin_err!("Error creating UDP Socket: {}", err),
            }
        }
        let Some(socket) = &self.socket else {
            return Ok(());
        };
        match socket.send_to(packet, self.address) {
            Ok(_) => Ok(()),
            Err(err) => plugin_err!("Error sending UDP message: {}", err),
        }
    }
}

impl PluginOutputTrait for NetUdpTpm2Output {
    fn init(&mut self) -> PluginResult<()> {
        Ok(())
    }

    fn send(&mut self, data: &Frame) -> PluginResult<()> {
        let rgb = data.rgb();
        if rgb.len() * 3 + 5 <= self.max_packet_length {
            return self.send_packet(&tpm2_frame(rgb)?);
        }

        // split into TPM2.net packets
        // FIXME length of all packets should be ideally the same to make life(memory allocation) on the receiver side easier
        let per_packet = (self.max_packet_length - NET_OVERHEAD) / 3;
        let count = rgb.len().div_ceil(per_packet);
        if count > 255 {
            return plugin_err!(
                "Error sending TPM2.net message: the number of total packets needed ({}) exceeds the allowed limit of 255",
                count
            );
        }
        for (i, chunk) in rgb.chunks(per_packet).enumerate() {
            let size = chunk.len() * 3;
            let mut packet = Vec::with_capacity(size + NET_OVERHEAD);
            packet.extend_from_slice(&[0x9C, 0xDA]);
            packet.extend_from_slice(&(size as u16).to_be_bytes());
            packet.extend_from_slice(&[i as u8 + 1, count as u8]);
            for pixel in chunk {
                packet.extend_from_slice(&[pixel.g, pixel.r, pixel.b]);
            }
            packet.push(0x36);
            self.send_packet(&packet)?;
        }
        Ok(())
    }
}

export_plugin!(output, NAME, NetUdpTpm2Output::create);
