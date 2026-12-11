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
        None => {
            let mut exepath = std::env::current_exe().unwrap();
            exepath.pop();
            exepath.into_os_string().into_string().unwrap()
        }
    };

    let mut engine = LightorosEngine::new();
    engine
        .start(config_str.clone(), plugin_folder.clone())
        .unwrap();

    println!("Will loop");
    loop {
        let mut guess = String::new();

        let read = std::io::stdin()
            .read_line(&mut guess)
            .expect("Failed to read line");
        if read == 0 {
            // stdin closed (e.g. running as a service): keep the engine running without busy-looping
            std::thread::park();
            continue;
        }

        let input = guess.trim();
        println!("CMD: {}", input);

        if input == "stop" {
            println!("Stopping engine");
            engine.stop().unwrap()
        } else if input == "start" {
            println!("Starting engine");
            engine
                .start(config_str.clone(), plugin_folder.clone())
                .unwrap()
        }
    }
}
