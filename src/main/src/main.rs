use clap::Parser;
use lightoros_engine::*;
use std::fs;

/// Flexible LED controlling engine
#[derive(Parser)]
#[command(name = "lightoros", version)]
struct Args {
    /// Sets a custom config file
    #[arg(short, long, value_name = "FILE")]
    config: String,
    /// Sets the path to the plugins folder (default: folder of the executable)
    #[arg(short, long = "plugins_dir", value_name = "FOLDER")]
    plugins_dir: Option<String>,
}

fn main() {
    let args = Args::parse();

    let cfg_path = &args.config;
    let config_str = match fs::read_to_string(cfg_path) {
        Ok(text) => text,
        Err(error) => {
            eprintln!("Error reading config file '{}': {}", cfg_path, error);
            std::process::exit(1);
        }
    };

    println!("Config file '{}' loaded.", cfg_path);

    let plugin_folder = match args.plugins_dir {
        Some(dir) => dir,
        None => match exe_folder() {
            Some(dir) => dir,
            None => {
                eprintln!("Cannot determine the folder of the executable, use --plugins_dir");
                std::process::exit(1);
            }
        },
    };

    let mut engine = LightorosEngine::new();
    if let Err(err) = engine.start(config_str.clone(), plugin_folder.clone()) {
        eprintln!("Error starting engine: {}", err);
        std::process::exit(1);
    }

    // commands on stdin: "stop", "start"
    for line in std::io::stdin().lines() {
        let line = match line {
            Ok(line) => line,
            Err(err) => {
                eprintln!("Error reading command: {}", err);
                break;
            }
        };
        let result = match line.trim() {
            "stop" => engine.stop(),
            "start" => engine.start(config_str.clone(), plugin_folder.clone()),
            "" => Ok(()),
            other => {
                eprintln!("Unknown command '{}', use 'start' or 'stop'", other);
                Ok(())
            }
        };
        if let Err(err) = result {
            eprintln!("{}", err);
        }
    }

    // stdin closed (e.g. running as a service): keep the engine running
    loop {
        std::thread::park();
    }
}

fn exe_folder() -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    exe.parent()?.to_str().map(str::to_string)
}
