use libloading::Library;
use lightoros_plugin_base::transform::CreateTransformPluginResult;
use lightoros_plugin_base::*;
use serde_json::json;
use std::sync::LazyLock;

use image::GenericImageView;

// static, never dropped: objects created by the plugin (vtables, &'static str) must not outlive the library
static LIB: LazyLock<Library> =
    LazyLock::new(|| unsafe { Library::new(test_cdylib::build_current_project()) }.unwrap());

fn load_lib() -> &'static Library {
    &LIB
}

fn get_info() -> PluginInfo {
    let lib = load_lib();
    let info_func = unsafe { lib.get::<fn() -> PluginInfo>(b"info").unwrap() };
    info_func()
}

fn call_create(config: &serde_json::Value) -> CreateTransformPluginResult {
    let lib = load_lib();
    let create_func = unsafe {
        lib.get::<fn(&serde_json::Value) -> CreateTransformPluginResult>(b"create")
            .unwrap()
    };
    create_func(config)
}

#[test]
fn test_get_info() {
    let plugin_info = get_info();
    assert_eq!(plugin_info.name, "CropImageBlackBorderTransform");
    assert!(plugin_info.kind == lightoros_plugin_base::PluginKind::Transform);
    assert_eq!(plugin_info.api_version, lightoros_plugin_base::API_VERSION);
    assert_eq!(
        plugin_info.filename,
        "lightoros_transform_crop_image_black_border"
    );
}

#[test]
fn test_create() {
    let config = json!({
        "threshold": 0xFF
    });
    assert!(call_create(&config).is_ok());
}

#[test]
fn test_create_with_empty_config() {
    let config = json!({});
    assert!(call_create(&config).is_err());
}

#[test]
fn test_detect_borders() {
    let config = json!({
        "threshold": 20
    });

    let plugin = call_create(&config);
    assert!(plugin.is_ok());
    let plugin = plugin.unwrap();

    let width_input = 20;
    let height_input = 10;

    let mut out: Vec<RGB> = Vec::with_capacity(width_input * height_input);

    for y in 0..height_input {
        for _x in 0..width_input {
            if y < 2 || y > height_input - 3 {
                out.push(RGB { r: 0, g: 0, b: 0 });
            } else {
                out.push(RGB {
                    r: 0xFF,
                    g: 0,
                    b: 0,
                });
            }
        }
    }

    let data = Frame::image(out, width_input as usize, height_input as usize).unwrap();
    let result = plugin.transform(&data);
    assert!(result.is_ok());
    let result = result.unwrap();

    let width_output: usize = result.width();
    let height_output: usize = result.height();

    assert_eq!(width_output, 20);
    assert_eq!(height_output, 6);
}

#[test]
fn test_detect_borders_on_test_image() {
    let img = image::open("tests/test_image.png").unwrap();
    let dimensions = img.dimensions();

    let config = json!({
        "threshold": 20
    });

    let plugin = call_create(&config);
    assert!(plugin.is_ok());
    let plugin = plugin.unwrap();

    let mut out: Vec<RGB> = Vec::with_capacity(dimensions.0 as usize * dimensions.1 as usize);

    let rgba_img = img.as_rgba8().unwrap();
    for y in 0..dimensions.1 {
        for x in 0..dimensions.0 {
            let pixel = rgba_img.get_pixel(x, y);
            out.push(RGB {
                r: pixel[0],
                g: pixel[1],
                b: pixel[2],
            })
        }
    }

    let data = Frame::image(out, dimensions.0 as usize, dimensions.1 as usize).unwrap();

    let result = plugin.transform(&data);
    assert!(result.is_ok());
    let result = result.unwrap();

    let width_output: usize = result.width();
    let height_output: usize = result.height();

    assert_eq!(width_output, 2048);
    assert_eq!(height_output, 858);

    let mut buffer: Vec<u8> = Vec::with_capacity(width_output * height_output * 3);

    for i in 0..width_output * height_output {
        let pixel: &RGB = &result.rgb()[i];
        buffer.push(pixel.r);
        buffer.push(pixel.g);
        buffer.push(pixel.b);
    }

    image::save_buffer(
        std::env::temp_dir().join("lightoros_test_image_cropped.png"),
        buffer.as_ref(),
        width_output as u32,
        height_output as u32,
        image::ColorType::Rgb8,
    )
    .unwrap();
}

#[test]
fn test_crop_left_right_keeps_content() {
    let plugin = call_create(&json!({ "threshold": 20 })).unwrap();
    // 6x4, black columns 0 and 5, content pixel value = x
    let mut rgb = Vec::new();
    for _y in 0..4 {
        for x in 0..6u8 {
            let v = if x == 0 || x == 5 { 0 } else { 100 + x };
            rgb.push(RGB { r: v, g: 0, b: 0 });
        }
    }
    let result = plugin.transform(&Frame::image(rgb, 6, 4).unwrap()).unwrap();
    assert_eq!((result.width(), result.height()), (4, 4));
    let reds: Vec<u8> = result.rgb().iter().map(|p| p.r).collect();
    assert_eq!(&reds[..4], &[101, 102, 103, 104]);
    assert_eq!(&reds[12..], &[101, 102, 103, 104]);
}

#[test]
fn test_black_frame_is_unchanged() {
    let plugin = call_create(&json!({ "threshold": 20 })).unwrap();
    let frame = Frame::image(vec![RGB { r: 0, g: 0, b: 0 }; 12], 4, 3).unwrap();
    let result = plugin.transform(&frame).unwrap();
    assert_eq!((result.width(), result.height()), (4, 3));
}
