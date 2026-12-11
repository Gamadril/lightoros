use serde::Deserialize;

use lightoros_plugin_base::transform::{CreateTransformPluginResult, PluginTransformTrait};
use lightoros_plugin_base::*;

const NAME: &str = "ConvertReverseTransform";

#[derive(Deserialize, Debug)]
struct Config {
    #[serde(default)]
    keep_first: bool,
}

struct ConvertReverseTransform {
    config: Config,
}

impl std::fmt::Display for ConvertReverseTransform {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        NAME.fmt(f)
    }
}

impl ConvertReverseTransform {
    fn create(config: &serde_json::Value) -> CreateTransformPluginResult {
        let config = plugin_config_or_return!(config.clone());
        let plugin = ConvertReverseTransform { config };
        Ok(Box::new(plugin))
    }
}

impl PluginTransformTrait for ConvertReverseTransform {
    fn transform(&self, data: &Frame) -> PluginResult<Frame> {
        let mut pixels = data.rgb().to_vec();
        let skip = usize::from(self.config.keep_first).min(pixels.len());
        pixels[skip..].reverse();
        Ok(Frame::strip(pixels))
    }
}

export_plugin!(transform, NAME, ConvertReverseTransform::create);

#[cfg(test)]
mod tests {
    use super::*;

    fn reverse(keep_first: bool, reds: &[u8]) -> Vec<u8> {
        let plugin = ConvertReverseTransform {
            config: Config { keep_first },
        };
        let rgb = reds.iter().map(|&r| RGB { r, g: 0, b: 0 }).collect();
        let frame = plugin.transform(&Frame::strip(rgb)).unwrap();
        frame.rgb().iter().map(|p| p.r).collect()
    }

    #[test]
    fn reverses_pixels() {
        assert_eq!(reverse(false, &[1, 2, 3]), vec![3, 2, 1]);
        assert_eq!(reverse(true, &[1, 2, 3]), vec![1, 3, 2]);
        assert!(reverse(true, &[]).is_empty());
    }
}
