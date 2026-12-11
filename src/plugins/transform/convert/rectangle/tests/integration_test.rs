use libloading::Library;
use lightoros_plugin_base::transform::CreateTransformPluginResult;
use lightoros_plugin_base::*;
use serde_json::json;
use std::sync::LazyLock;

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
    assert_eq!(plugin_info.name, "ConvertRectangleTransform");
    assert!(plugin_info.kind == lightoros_plugin_base::PluginKind::Transform);
    assert_eq!(plugin_info.api_version, lightoros_plugin_base::API_VERSION);
    assert_eq!(
        plugin_info.filename,
        "lightoros_transform_convert_rectangle"
    );
}

#[test]
fn test_create() {
    let config = json!({
        "drop_corners": false
    });
    assert!(call_create(&config).is_ok());
}

#[test]
fn test_create_with_empty_config() {
    let config = json!({});
    assert!(call_create(&config).is_err());
}

#[test]
fn test_with_corners() {
    let config = json!({
        "drop_corners": false
    });

    let plugin = call_create(&config);
    assert!(plugin.is_ok());
    let plugin = plugin.unwrap();

    let width_input = 20;
    let height_input = 16;

    let mut out: Vec<RGB> = Vec::with_capacity(width_input * height_input);

    for y in 0..height_input {
        for x in 0..width_input {
            out.push(RGB {
                r: x as u8,
                g: (100 + y) as u8,
                b: 0xAA,
            });
        }
    }

    let out_copy = out.clone();

    let data = Frame::image(out, width_input as usize, height_input as usize).unwrap();
    let result = plugin.transform(&data);
    assert!(result.is_ok());
    let result = result.unwrap();

    let rgb_data = result.rgb();
    assert!(rgb_data.len() == 68);

    for x in 0..width_input {
        let rgb_in = out_copy[x];
        let rgb_out = rgb_data[x];
        assert!(rgb_in.r == rgb_out.r && rgb_in.g == rgb_out.g && rgb_in.b == rgb_out.b);
    }

    for y in 0..height_input {
        let rgb_in = out_copy[width_input * y + width_input - 1];
        let rgb_out = rgb_data[width_input - 1 + y];
        assert!(rgb_in.r == rgb_out.r && rgb_in.g == rgb_out.g && rgb_in.b == rgb_out.b);
    }

    for x in 0..width_input {
        let rgb_in = out_copy[width_input * height_input - 1 - x];
        let rgb_out = rgb_data[width_input - 1 + height_input - 1 + x];
        assert!(rgb_in.r == rgb_out.r && rgb_in.g == rgb_out.g && rgb_in.b == rgb_out.b);
    }

    for y in 0..height_input {
        let rgb_in = out_copy[width_input * (height_input - 1 - y)];
        let rgb_out = rgb_data[((width_input - 1) * 2 + height_input - 1 + y) % rgb_data.len()];
        assert!(rgb_in.r == rgb_out.r && rgb_in.g == rgb_out.g && rgb_in.b == rgb_out.b);
    }
}
