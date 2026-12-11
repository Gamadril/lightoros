use lightoros_plugin_base::transform::{CreateTransformPluginResult, PluginTransformTrait};
use lightoros_plugin_base::*;
use serde::Deserialize;

const NAME: &str = "ResizeImageTransform";

#[derive(Deserialize, Debug)]
struct Config {
    width: usize,
    height: usize,
}

struct ResizeImageTransform {
    config: Config,
}

impl std::fmt::Display for ResizeImageTransform {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        NAME.fmt(f)
    }
}

impl ResizeImageTransform {
    fn create(config: &serde_json::Value) -> CreateTransformPluginResult {
        let config = plugin_config_or_return!(config.clone());
        if config.width == 0 || config.height == 0 {
            return plugin_err!("Invalid size {}x{}", config.width, config.height);
        }

        let plugin = ResizeImageTransform { config };
        Ok(Box::new(plugin))
    }
}

impl PluginTransformTrait for ResizeImageTransform {
    fn transform(&self, data: &Frame) -> PluginResult<Frame> {
        let rgb_data = data.rgb();

        let src_width: usize = data.width();
        let src_height: usize = data.height();
        if rgb_data.is_empty() {
            return plugin_err!("Cannot resize an empty frame");
        }

        // resize using nearest neighbour
        let width_ratio: f32 = src_width as f32 / self.config.width as f32;
        let height_ratio: f32 = src_height as f32 / self.config.height as f32;

        let size = self.config.width * self.config.height;
        let mut data_out: Vec<RGB> = Vec::with_capacity(size);

        for y in 0..self.config.height {
            for x in 0..self.config.width {
                let px = ((x as f32 + 0.5) * width_ratio).floor() as usize;
                let py = ((y as f32 + 0.5) * height_ratio).floor() as usize;
                let pixel: &RGB = &rgb_data[py * src_width + px];
                data_out.push(RGB {
                    r: pixel.r,
                    g: pixel.g,
                    b: pixel.b,
                });
            }
        }

        let result = Frame::image(
            data_out,
            self.config.width as usize,
            self.config.height as usize,
        )?;

        Ok(result)
    }
}

export_plugin!(transform, NAME, ResizeImageTransform::create);
