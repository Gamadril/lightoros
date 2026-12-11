use libloading::Library;
use lightoros_plugin_base::output::CreateOutputPluginResult;
use lightoros_plugin_base::*;
use serde_json::json;
use std::io::Read;
use std::os::unix::fs::OpenOptionsExt;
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

fn call_create(config: &serde_json::Value) -> CreateOutputPluginResult {
    let lib = load_lib();
    let create_func = unsafe {
        lib.get::<fn(&serde_json::Value) -> CreateOutputPluginResult>(b"create")
            .unwrap()
    };
    create_func(config)
}

#[test]
fn test_get_info() {
    let plugin_info = get_info();
    assert_eq!(plugin_info.name, "FilesystemPipeOutput");
    assert!(plugin_info.kind == lightoros_plugin_base::PluginKind::Output);
    assert_eq!(plugin_info.api_version, lightoros_plugin_base::API_VERSION);
    assert_eq!(plugin_info.filename, "lightoros_output_filesystem_pipe");
}

#[test]
fn test_create() {
    let config = json!({
        "path": "./pipe_file",
        "protocol": "tpm2"
    });
    assert!(call_create(&config).is_ok());
}

#[test]
fn test_create_with_empty_config() {
    let config = json!({});
    let plugin = call_create(&config);
    assert!(plugin.is_err());
}

#[test]
fn test_create_with_init() {
    let config = json!({
        "path": "./pipe_file_1",
        "protocol": "tpm2"
    });
    let plugin = call_create(&config);
    assert!(plugin.is_ok());
    let mut plugin = plugin.unwrap();
    let res = plugin.init();
    assert!(res.is_ok());
    std::fs::remove_file("./pipe_file_1").unwrap();
}

#[test]
fn test_create_with_send() {
    let config = json!({
        "path": "./pipe_file_2",
        "protocol": "tpm2"
    });
    let plugin = call_create(&config);
    assert!(plugin.is_ok());
    let mut plugin = plugin.unwrap();
    assert!(plugin.init().is_ok());

    let size = 10;
    let mut out: Vec<RGB> = Vec::with_capacity(size);
    for _i in 0..size {
        out.push(RGB { r: 255, g: 0, b: 0 })
    }
    let data = Frame::strip(out);

    // no reader: fails right away instead of blocking
    assert!(plugin.send(&data).is_err());

    // with reader (non-blocking open of the read side does not wait for a writer)
    let mut reader = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK)
        .open("./pipe_file_2")
        .unwrap();
    assert!(plugin.send(&data).is_ok());

    let mut received = [0u8; 35];
    reader.read_exact(&mut received).unwrap();
    assert_eq!(&received[..5], &[0xC9, 0xDA, 0, 30, 0]);
    assert_eq!(received[34], 0x36);
    std::fs::remove_file("./pipe_file_2").unwrap();
}
