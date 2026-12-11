use lightoros_plugin_base::transform::{CreateTransformPluginResult, PluginTransformTrait};
use lightoros_plugin_base::*;

use serde::{Deserialize, Serialize};

const NAME: &str = "CropImageBlackBorderTransform";

#[derive(Serialize, Deserialize, Debug)]
struct Config {
    threshold: u8,
}

struct CropImageBlackBorderTransform {
    config: Config,
}

impl std::fmt::Display for CropImageBlackBorderTransform {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        NAME.fmt(f)
    }
}

impl CropImageBlackBorderTransform {
    fn create(config: &serde_json::Value) -> CreateTransformPluginResult {
        let config = plugin_config_or_return!(config.clone());

        let plugin = CropImageBlackBorderTransform { config };
        Ok(Box::new(plugin))
    }

    fn is_black(&self, pixel: &RGB) -> bool {
        pixel.r <= self.config.threshold
            && pixel.g <= self.config.threshold
            && pixel.b <= self.config.threshold
    }
}

impl PluginTransformTrait for CropImageBlackBorderTransform {
    fn transform(&self, data: &Frame) -> PluginResult<Frame> {
        let rgb = data.rgb();
        let (width, height) = (data.width(), data.height());
        if rgb.is_empty() {
            return Ok(data.clone());
        }

        // borders are detected on the middle column and the middle row
        let column = |y: usize| &rgb[y * width + width / 2];
        let row = |x: usize| &rgb[(height / 2) * width + x];
        let top = (0..height).find(|&y| !self.is_black(column(y)));
        let bottom = (0..height).rev().find(|&y| !self.is_black(column(y)));
        let left = (0..width).find(|&x| !self.is_black(row(x)));
        let right = (0..width).rev().find(|&x| !self.is_black(row(x)));

        let (Some(top), Some(bottom), Some(left), Some(right)) = (top, bottom, left, right) else {
            return Ok(data.clone()); // black frame, nothing to crop
        };

        let mut data_out = Vec::with_capacity((right + 1 - left) * (bottom + 1 - top));
        for y in top..=bottom {
            data_out.extend_from_slice(&rgb[y * width + left..=y * width + right]);
        }
        Frame::image(data_out, right + 1 - left, bottom + 1 - top)
    }
}

export_plugin!(transform, NAME, CropImageBlackBorderTransform::create);
