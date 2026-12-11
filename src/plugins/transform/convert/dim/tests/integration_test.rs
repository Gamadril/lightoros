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
    assert_eq!(plugin_info.name, "ConvertDimTransform");
    assert!(plugin_info.kind == lightoros_plugin_base::PluginKind::Transform);
    assert_eq!(plugin_info.api_version, lightoros_plugin_base::API_VERSION);
    assert_eq!(plugin_info.filename, "lightoros_transform_convert_dim");
}

#[test]
fn test_create() {
    let config = json!({
        "brightness": 100
    });
    assert!(call_create(&config).is_ok());
}

#[test]
fn test_create_with_invalid_config() {
    let config = json!({});
    assert!(call_create(&config).is_err());
}

#[test]
fn test_create_with_invalid_config_brightness() {
    let config = json!({
        "brightness": 101
    });
    assert!(call_create(&config).is_err());
}

#[test]
fn test_create_with_empty_config() {
    let config = json!({});
    assert!(call_create(&config).is_err());
}
