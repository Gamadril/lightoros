use libloading::Library;
use lightoros_plugin_base::input::CreateInputPluginResult;
use lightoros_plugin_base::*;
use serde_json::json;
use std::io::Write;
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
    assert_eq!(plugin_info.name, "RemoteScreenPipeGrabberInput");
    assert!(plugin_info.kind == lightoros_plugin_base::PluginKind::Input);
    assert_eq!(plugin_info.api_version, lightoros_plugin_base::API_VERSION);
    assert_eq!(plugin_info.filename, "lightoros_input_grabber_remote_pipe");
}

#[test]
fn test_create() {
    let config = json!({
        "path": "./pipe_file"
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
        "path": "./pipe_file"
    });
    let plugin = call_create(&config);
    assert!(plugin.is_ok());
    let mut plugin = plugin.unwrap();
    /*
    std::thread::spawn(|| {
        std::thread::sleep(std::time::Duration::from_millis(100));
        File::create("./pipe_file").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(100));
    });
    */
    assert!(plugin.init().is_ok());
}

#[test]
fn test_get_returns_none_without_data_and_frame_with_data() {
    let path = std::env::temp_dir().join(format!("lightoros_pipe_in_{}", std::process::id()));
    let config = json!({ "path": path.to_str().unwrap() });
    let mut plugin = call_create(&config).unwrap();
    assert!(plugin.init().is_ok());

    // no writer: get() must not block forever
    let started = std::time::Instant::now();
    assert!(plugin.get().unwrap().is_none());
    assert!(started.elapsed() < POLL_TIMEOUT * 2);

    // frame: u32 size, u16 width, u16 height, RGB data (2x1)
    let mut frame: Vec<u8> = vec![0, 0, 0, 10, 0, 2, 0, 1];
    frame.extend_from_slice(&[1, 2, 3, 4, 5, 6]);
    std::fs::OpenOptions::new()
        .write(true)
        .open(&path)
        .unwrap()
        .write_all(&frame)
        .unwrap();

    let frame = plugin.get().unwrap().unwrap();
    assert_eq!((frame.width(), frame.height()), (2, 1));
    assert_eq!(frame.rgb()[1].b, 6);
    std::fs::remove_file(&path).unwrap();
}
