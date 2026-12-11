use libloading::Library;
use lightoros_plugin_base::input::CreateInputPluginResult;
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

fn call_create(config: &serde_json::Value) -> CreateInputPluginResult {
    let lib = load_lib();
    let create_func = unsafe {
        lib.get::<fn(&serde_json::Value) -> CreateInputPluginResult>(b"create")
            .unwrap()
    };
    create_func(config)
}

#[test]
fn test_get_info() {
    let plugin_info = get_info();
    assert_eq!(plugin_info.name, "FilesystemInputTPM2");
    assert!(plugin_info.kind == lightoros_plugin_base::PluginKind::Input);
    assert_eq!(plugin_info.api_version, lightoros_plugin_base::API_VERSION);
    assert_eq!(plugin_info.filename, "lightoros_input_filesystem_tpm2");
}

#[test]
fn test_create() {
    let config = json!({
        "files": [
            ""
        ],
        "repeat": false,
        "delay_frame": 100,
        "delay_file": 5000
    });
    assert!(call_create(&config).is_ok());
}

#[test]
fn test_create_with_empty_config() {
    let config = json!({});
    assert!(call_create(&config).is_err());
}

#[test]
fn test_create_with_missing_config_value() {
    let config = json!({
        "files": [
            ""
        ],
        "repeat": false,
        "delay_file": 5000
    });
    assert!(call_create(&config).is_err());
}

#[test]
fn test_create_with_empty_files_list() {
    let config = json!({
        "files": [],
        "repeat": false,
        "delay_frame": 100,
        "delay_file": 5000
    });
    let plugin = call_create(&config);
    assert!(plugin.is_ok());
    let mut plugin = plugin.unwrap();
    assert!(plugin.init().is_ok());
    assert!(plugin.get().is_err());
}
